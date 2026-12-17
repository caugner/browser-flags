//! `validate`: schemas, ordering and count invariants, email redaction, replay check.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::commit_meta::EMAIL;
use crate::diff;
use crate::git::Git;
use crate::model::{
    Action, Event, FlagsFile, Meta, MetaRule, MilestonesFile, Shard, Sources, Status, Variant,
};
use crate::pipeline::{self, ParseFn};
use crate::{browsers, store, week};

const SCHEMAS: [(&str, &str); 5] = [
    ("meta", include_str!("../../schema/meta.schema.json")),
    (
        "milestones",
        include_str!("../../schema/milestones.schema.json"),
    ),
    ("sources", include_str!("../../schema/sources.schema.json")),
    ("flags", include_str!("../../schema/flags.schema.json")),
    ("events", include_str!("../../schema/events.schema.json")),
];

#[derive(Debug, Default)]
pub struct Report {
    pub violations: Vec<String>,
    pub files_checked: usize,
    /// (source, flag) pairs where the replayed events differ from the definitions at HEAD.
    pub replay_mismatches: Option<usize>,
    pub replay_examples: Vec<String>,
    /// Email-like strings outside commit subjects (pref values), reported but not a violation.
    pub email_like_values: usize,
}

struct Schemas(HashMap<&'static str, jsonschema::Validator>);

impl Schemas {
    fn load() -> Result<Self> {
        let mut map = HashMap::new();
        for (name, text) in SCHEMAS {
            let value: Value = serde_json::from_str(text)?;
            let validator = jsonschema::validator_for(&value)
                .map_err(|e| anyhow::anyhow!("schema {name}: {e}"))?;
            map.insert(name, validator);
        }
        Ok(Schemas(map))
    }

    /// Returns the typed value only when the file parses; schema errors are recorded either way.
    fn check<T: serde::de::DeserializeOwned>(
        &self,
        schema: &str,
        path: &Path,
        report: &mut Report,
    ) -> Result<Option<T>> {
        let text = fs::read_to_string(path).with_context(|| path.display().to_string())?;
        report.files_checked += 1;
        let value: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                report
                    .violations
                    .push(format!("{}: invalid JSON: {e}", path.display()));
                return Ok(None);
            }
        };
        for e in self.0[schema].iter_errors(&value).take(20) {
            report.violations.push(format!(
                "{}: schema: {} at {}",
                path.display(),
                e,
                e.instance_path()
            ));
        }
        report.email_like_values += EMAIL.find_iter(&text).count();
        match serde_json::from_value(value) {
            Ok(t) => Ok(Some(t)),
            Err(e) => {
                report.violations.push(format!("{}: {e}", path.display()));
                Ok(None)
            }
        }
    }
}

pub fn validate(data: &Path, repo: Option<&Path>, parse_fn: ParseFn) -> Result<Report> {
    let schemas = Schemas::load()?;
    let mut report = Report::default();
    let mut browsers_found = Vec::new();
    for entry in fs::read_dir(data).with_context(|| format!("reading {}", data.display()))? {
        let path = entry?.path();
        if path.join("meta.json").is_file() {
            browsers_found.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    browsers_found.sort();
    if browsers_found.is_empty() {
        report.violations.push(format!(
            "{}: no browser directory with meta.json",
            data.display()
        ));
    }
    for browser in browsers_found {
        validate_browser(data, &browser, repo, parse_fn, &schemas, &mut report)?;
    }
    Ok(report)
}

fn validate_browser(
    data: &Path,
    browser: &str,
    repo: Option<&Path>,
    parse_fn: ParseFn,
    schemas: &Schemas,
    report: &mut Report,
) -> Result<()> {
    let dir = store::browser_dir(data, browser);
    let meta: Option<Meta> = schemas.check("meta", &dir.join("meta.json"), report)?;
    let sources: Option<Sources> = if dir.join("sources.json").is_file() {
        schemas.check("sources", &dir.join("sources.json"), report)?
    } else {
        report
            .violations
            .push(format!("{}: missing sources.json", dir.display()));
        None
    };
    let flags: Option<FlagsFile> = if dir.join("flags.json").is_file() {
        schemas.check("flags", &dir.join("flags.json"), report)?
    } else {
        report
            .violations
            .push(format!("{}: missing flags.json", dir.display()));
        None
    };

    let mut shards: Vec<Shard> = Vec::new();
    for path in store::shard_files(data, browser)? {
        let Some(shard) = schemas.check::<Shard>("events", &path, report)? else {
            continue;
        };
        check_shard(&path, &shard, browser, report);
        shards.push(shard);
    }

    if let (Some(meta), Some(flags)) = (&meta, &flags)
        && meta.last_commit != flags.commit
    {
        report.violations.push(format!(
            "{}: flags.json commit {} differs from meta.json last_commit {}",
            dir.display(),
            flags.commit,
            meta.last_commit
        ));
    }
    if let Some(flags) = &flags {
        check_flags(&dir, flags, sources.as_ref(), &shards, report);
    }
    let milestones_path = dir.join("milestones.json");
    if milestones_path.is_file()
        && let Some(table) =
            schemas.check::<MilestonesFile>("milestones", &milestones_path, report)?
    {
        check_milestones(&milestones_path, &table, browser, report);
    }

    if let (Some(repo), Some(meta)) = (repo, &meta) {
        let spec = browsers::get(browser)
            .with_context(|| format!("unknown browser `{browser}` in data"))?;
        let git = Git::new(repo);
        let defs = pipeline::definitions_at(&git, &spec, &meta.last_commit, parse_fn)?;
        let positions = pipeline::replay_positions(&git, &meta.last_commit, &shards)?;
        replay_check(&shards, &defs, &positions, &spec.source_rules(), report);
    }
    Ok(())
}

/// Milestones and their branch-point positions must both strictly increase.
fn check_milestones(path: &Path, table: &MilestonesFile, browser: &str, report: &mut Report) {
    let name = path.display();
    if table.browser != browser {
        report
            .violations
            .push(format!("{name}: browser {} in {browser}/", table.browser));
    }
    for pair in table.milestones.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.milestone >= b.milestone || a.position >= b.position {
            report.violations.push(format!(
                "{name}: milestone {} (position {}) is not before milestone {} (position {})",
                a.milestone, a.position, b.milestone, b.position
            ));
        }
    }
}

fn check_shard(path: &Path, shard: &Shard, browser: &str, report: &mut Report) {
    let name = path.display();
    let mut bad = |msg: String| report.violations.push(format!("{name}: {msg}"));

    let expected = store::shard_path(Path::new(""), browser, &shard.week);
    if !path.ends_with(&expected) {
        bad(format!(
            "week label {} does not match the file path",
            shard.week
        ));
    }
    if shard.browser != browser {
        bad(format!(
            "browser {} does not match its directory",
            shard.browser
        ));
    }

    let mut previous: Option<(&str, &str)> = None;
    let mut seen_commits = HashSet::new();
    for c in &shard.commits {
        let key = (c.date.as_str(), c.sha.as_str());
        if previous.is_some_and(|p| p >= key) {
            bad(format!(
                "commits not strictly sorted by (date, sha) at {}",
                c.sha
            ));
        }
        previous = Some(key);
        if !seen_commits.insert(c.sha.as_str()) {
            bad(format!("duplicate commit {}", c.sha));
        }
        let secs = chrono::DateTime::parse_from_rfc3339(&c.date).map(|d| d.timestamp());
        match secs {
            Ok(s) if week::iso_week(s) != shard.week => {
                bad(format!(
                    "commit {} dated {} is not in {}",
                    c.sha, c.date, shard.week
                ));
            }
            Err(e) => bad(format!("commit {} has a bad date: {e}", c.sha)),
            _ => {}
        }
        if EMAIL.is_match(&c.subject) {
            bad(format!(
                "commit {} subject contains an email address",
                c.sha
            ));
        }
    }

    let dates: HashMap<&str, &str> = shard
        .commits
        .iter()
        .map(|c| (c.sha.as_str(), c.date.as_str()))
        .collect();
    let mut counts: HashMap<&str, u32> = HashMap::new();
    let mut previous = None;
    let mut keys = HashSet::new();
    for e in &shard.events {
        let key = store::sort_key(e, &dates);
        if previous.is_some_and(|p| p >= key) {
            bad(format!(
                "events not strictly sorted at {} {} {}",
                e.commit, e.flag, e.source
            ));
        }
        previous = Some(key);
        if !keys.insert(store::dedupe_key(e)) {
            bad(format!(
                "duplicate event {} {} {}",
                e.commit, e.flag, e.source
            ));
        }
        if !dates.contains_key(e.commit.as_str()) {
            bad(format!("event commit {} has no commit record", e.commit));
        }
        *counts.entry(e.commit.as_str()).or_default() += 1;
    }
    for c in &shard.commits {
        let n = counts.get(c.sha.as_str()).copied().unwrap_or(0);
        if c.events != n {
            bad(format!(
                "commit {} says {} events but the shard has {n}",
                c.sha, c.events
            ));
        }
    }
}

fn check_flags(
    dir: &Path,
    flags: &FlagsFile,
    sources: Option<&Sources>,
    shards: &[Shard],
    report: &mut Report,
) {
    let name = dir.join("flags.json");
    let mut bad = |msg: String| report.violations.push(format!("{}: {msg}", name.display()));
    let order: Vec<&str> = sources
        .map(|s| s.sources.iter().map(|s| s.id.as_str()).collect())
        .unwrap_or_default();
    let rank = |s: &str| order.iter().position(|o| *o == s).unwrap_or(usize::MAX);

    let mut events: HashMap<&str, u32> = HashMap::new();
    for e in shards.iter().flat_map(|s| s.events.iter()) {
        *events.entry(e.flag.as_str()).or_default() += 1;
    }
    let mut previous: Option<&str> = None;
    for f in &flags.flags {
        if previous.is_some_and(|p| p >= f.name.as_str()) {
            bad(format!("flags not strictly sorted by name at {}", f.name));
        }
        previous = Some(&f.name);
        let mut expected: Vec<&str> = f.defs.keys().map(String::as_str).collect();
        expected.sort_by(|a, b| (rank(a), a).cmp(&(rank(b), b)));
        if expected != f.sources.iter().map(String::as_str).collect::<Vec<_>>() {
            bad(format!(
                "{}: sources are not the keys of defs in registry order",
                f.name
            ));
        }
        if f.status == Status::Removed && !f.lines.is_empty() {
            bad(format!("{}: removed flag has lines", f.name));
        } else if let Some(problem) = store::lines_problem(&f.defs, &f.lines) {
            bad(format!("{}: {problem}", f.name));
        }
        let n = events.get(f.name.as_str()).copied().unwrap_or(0);
        if f.events != n {
            bad(format!(
                "{}: says {} events but the shards have {n}",
                f.name, f.events
            ));
        }
    }
}

/// Replays events in topological order and compares with `heads`. Definitions that differ only
/// in untracked ways (e.g. `bool` vs `RelaxedAtomicBool`) are equal, as such changes emit no event.
fn replay_check(
    shards: &[Shard],
    heads: &pipeline::Definitions,
    positions: &HashMap<String, usize>,
    rules: &[diff::SourceRules],
    report: &mut Report,
) {
    let mut state: BTreeMap<(String, String), Vec<Variant>> = BTreeMap::new();
    let mut replay: Vec<&Event> = shards.iter().flat_map(|s| s.events.iter()).collect();
    // Like `store::build_flags`: commits beyond a shallow boundary are older, so they go first.
    replay.sort_by_key(|e| positions.get(&e.commit).map_or(0, |p| p + 1));
    for e in replay {
        let key = (e.flag.clone(), e.source.clone());
        match e.action {
            Action::Added | Action::Changed => {
                state.insert(key, e.after.clone().unwrap_or_default());
            }
            Action::Removed => {
                state.remove(&key);
            }
            Action::Moved => {
                if let Some(from) = &e.from {
                    state.remove(&(e.flag.clone(), from.clone()));
                }
                state.insert(key, e.after.clone().unwrap_or_default());
            }
        }
    }
    let mut expected: BTreeMap<(String, String), &Vec<Variant>> = BTreeMap::new();
    for (flag, by_source) in heads {
        for (source, variants) in by_source {
            expected.insert((flag.clone(), source.clone()), variants);
        }
    }
    let mut mismatches = 0;
    let keys: std::collections::BTreeSet<&(String, String)> =
        state.keys().chain(expected.keys()).collect();
    for key in keys {
        let same = match (state.get(key), expected.get(key).copied()) {
            (Some(a), Some(b)) => {
                let meta = rules
                    .iter()
                    .find(|r| r.id == key.1)
                    .map_or(MetaRule::MirrorGated, |r| r.meta);
                diff::classify_changes(a, b, meta).is_empty()
            }
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            mismatches += 1;
            if report.replay_examples.len() < 10 {
                let how = match (state.contains_key(key), expected.contains_key(key)) {
                    (true, false) => "only in replay",
                    (false, true) => "only at HEAD",
                    _ => "values differ",
                };
                report
                    .replay_examples
                    .push(format!("{} in {}: {how}", key.0, key.1));
            }
        }
    }
    *report.replay_mismatches.get_or_insert(0) += mismatches;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FlagRecord, SCHEMA_VERSION};

    fn variant() -> Variant {
        Variant {
            when: None,
            value: "1".into(),
            ty: "int".into(),
            kind: None,
            locked: false,
            sticky: false,
            mirror: None,
            meta: BTreeMap::new(),
        }
    }

    #[test]
    fn check_flags_reports_misaligned_lines() {
        struct Case {
            name: &'static str,
            status: Status,
            lines: &'static [(&'static str, &'static [u32])],
            want: Option<&'static str>,
        }
        let cases = [
            Case {
                name: "aligned",
                status: Status::Active,
                lines: &[("a", &[3])],
                want: None,
            },
            Case {
                name: "no lines",
                status: Status::Active,
                lines: &[],
                want: None,
            },
            Case {
                name: "length differs",
                status: Status::Active,
                lines: &[("a", &[3, 4])],
                want: Some("2 lines for 1 variants"),
            },
            Case {
                name: "source without defs",
                status: Status::Active,
                lines: &[("b", &[3])],
                want: Some("which has no definitions"),
            },
            Case {
                name: "removed flag with lines",
                status: Status::Removed,
                lines: &[("a", &[3])],
                want: Some("removed flag has lines"),
            },
        ];
        for c in cases {
            let flag = FlagRecord {
                name: "f".into(),
                status: c.status,
                sources: vec!["a".into()],
                defs: BTreeMap::from([("a".to_string(), vec![variant()])]),
                first: None,
                last: None,
                removed: None,
                events: 0,
                doc: BTreeMap::new(),
                lines: c
                    .lines
                    .iter()
                    .map(|(s, l)| ((*s).into(), l.to_vec()))
                    .collect(),
            };
            let file = FlagsFile {
                schema: SCHEMA_VERSION,
                browser: "firefox".into(),
                commit: "c".into(),
                flags: vec![flag],
            };
            let mut report = Report::default();
            check_flags(Path::new("d"), &file, None, &[], &mut report);
            match c.want {
                None => assert!(report.violations.is_empty(), "{}: {report:?}", c.name),
                Some(w) => assert!(
                    report.violations.iter().any(|v| v.contains(w)),
                    "{}: {:?}",
                    c.name,
                    report.violations
                ),
            }
        }
    }
}
