//! Reads, merges and writes the on-disk dataset. Files are only rewritten when their bytes change.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::jsonfmt;
use crate::model::{
    Action, CommitRecord, Event, FlagRecord, FlagsFile, Meta, MilestonesFile, Ref, SCHEMA_VERSION,
    Shard, Sources, Status, Variant,
};
use crate::pipeline::Heads;

pub fn browser_dir(data: &Path, browser: &str) -> PathBuf {
    data.join(browser)
}

fn events_dir(data: &Path, browser: &str) -> PathBuf {
    browser_dir(data, browser).join("events")
}

/// `<data>/<browser>/events/<isoYear>/<week>.json`.
pub fn shard_path(data: &Path, browser: &str, week: &str) -> PathBuf {
    let year = week.split('-').next().unwrap_or(week);
    events_dir(data, browser)
        .join(year)
        .join(format!("{week}.json"))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

pub fn read_shard(path: &Path) -> Result<Option<Shard>> {
    read_json(path)
}

pub fn read_meta(data: &Path, browser: &str) -> Result<Option<Meta>> {
    read_json(&browser_dir(data, browser).join("meta.json"))
}

pub fn read_milestones(data: &Path, browser: &str) -> Result<Option<MilestonesFile>> {
    read_json(&browser_dir(data, browser).join("milestones.json"))
}

pub fn read_flags(data: &Path, browser: &str) -> Result<Option<FlagsFile>> {
    read_json(&browser_dir(data, browser).join("flags.json"))
}

/// All `*.json` files below `events/`, sorted by path (which is chronological).
pub fn shard_files(data: &Path, browser: &str) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let root = events_dir(data, browser);
    let Ok(years) = fs::read_dir(&root) else {
        return Ok(files);
    };
    for year in years {
        let year = year?.path();
        if !year.is_dir() {
            continue;
        }
        for file in fs::read_dir(&year)? {
            let file = file?.path();
            if file.extension().is_some_and(|e| e == "json") {
                files.push(file);
            }
        }
    }
    files.sort();
    Ok(files)
}

pub fn read_shards(data: &Path, browser: &str) -> Result<Vec<Shard>> {
    shard_files(data, browser)?
        .iter()
        .map(|p| read_shard(p)?.with_context(|| format!("{} disappeared", p.display())))
        .collect()
}

/// Deletes shard files not in `keep`, and year directories left empty.
pub fn remove_stale_shards(data: &Path, browser: &str, keep: &HashSet<PathBuf>) -> Result<usize> {
    let mut removed = 0;
    for file in shard_files(data, browser)? {
        if !keep.contains(&file) {
            fs::remove_file(&file)?;
            removed += 1;
        }
    }
    if let Ok(years) = fs::read_dir(events_dir(data, browser)) {
        for year in years {
            let year = year?.path();
            if year.is_dir() && fs::read_dir(&year)?.next().is_none() {
                fs::remove_dir(&year)?;
            }
        }
    }
    Ok(removed)
}

type EventKey<'a> = (&'a str, &'a str, &'a str, Action);

fn event_key(e: &Event) -> EventKey<'_> {
    (&e.commit, &e.source, &e.flag, e.action)
}

/// Dedupes on `(commit, source, flag, action)`, sorts, and rewrites `events` counts.
/// New records replace existing ones with the same key.
pub fn merge_shard(
    existing: Option<Shard>,
    browser: &str,
    week: &str,
    commits: Vec<CommitRecord>,
    events: Vec<Event>,
) -> Shard {
    let (old_commits, old_events) = existing.map_or((vec![], vec![]), |s| (s.commits, s.events));

    let mut by_sha: BTreeMap<String, CommitRecord> = BTreeMap::new();
    for c in old_commits.into_iter().chain(commits) {
        by_sha.insert(c.sha.clone(), c);
    }
    let mut commits: Vec<CommitRecord> = by_sha.into_values().collect();
    commits.sort_by(|a, b| (&a.date, &a.sha).cmp(&(&b.date, &b.sha)));

    let mut unique: HashMap<(String, String, String, Action), Event> = HashMap::new();
    for e in old_events.into_iter().chain(events) {
        let key = (e.commit.clone(), e.source.clone(), e.flag.clone(), e.action);
        unique.insert(key, e);
    }
    let mut events: Vec<Event> = unique.into_values().collect();
    let dates: HashMap<&str, &str> = commits
        .iter()
        .map(|c| (c.sha.as_str(), c.date.as_str()))
        .collect();
    let date_of = |e: &Event| dates.get(e.commit.as_str()).copied().unwrap_or("");
    events.sort_by(|a, b| {
        (date_of(a), &a.commit, &a.flag, &a.source, a.action).cmp(&(
            date_of(b),
            &b.commit,
            &b.flag,
            &b.source,
            b.action,
        ))
    });

    let mut counts: HashMap<&str, u32> = HashMap::new();
    for e in &events {
        *counts.entry(e.commit.as_str()).or_default() += 1;
    }
    let counts: HashMap<String, u32> = counts.into_iter().map(|(k, v)| (k.into(), v)).collect();
    for c in &mut commits {
        c.events = counts.get(&c.sha).copied().unwrap_or(0);
    }

    Shard {
        schema: SCHEMA_VERSION,
        browser: browser.to_string(),
        week: week.to_string(),
        commits,
        events,
    }
}

/// Sort key shared with `validate`: (commit date, commit sha, flag, source, action).
pub fn sort_key<'a>(
    e: &'a Event,
    dates: &HashMap<&str, &'a str>,
) -> (&'a str, &'a str, &'a str, &'a str, Action) {
    (
        dates.get(e.commit.as_str()).copied().unwrap_or(""),
        &e.commit,
        &e.flag,
        &e.source,
        e.action,
    )
}

/// Dedupe key of an event.
pub fn dedupe_key(e: &Event) -> (&str, &str, &str, Action) {
    event_key(e)
}

fn write_if_changed(path: &Path, text: &str) -> Result<bool> {
    if fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text).with_context(|| format!("writing {}", path.display()))?;
    Ok(true)
}

/// Writes only if the bytes changed; returns whether it did.
pub fn write_shard(data: &Path, shard: &Shard) -> Result<bool> {
    write_if_changed(
        &shard_path(data, &shard.browser, &shard.week),
        &jsonfmt::shard_to_string(shard)?,
    )
}

pub fn write_flags(data: &Path, flags: &FlagsFile) -> Result<bool> {
    write_if_changed(
        &browser_dir(data, &flags.browser).join("flags.json"),
        &jsonfmt::flags_to_string(flags)?,
    )
}

pub fn write_meta(data: &Path, meta: &Meta) -> Result<bool> {
    write_if_changed(
        &browser_dir(data, &meta.browser).join("meta.json"),
        &jsonfmt::meta_to_string(meta)?,
    )
}

pub fn write_milestones(data: &Path, file: &MilestonesFile) -> Result<bool> {
    write_if_changed(
        &browser_dir(data, &file.browser).join("milestones.json"),
        &jsonfmt::milestones_to_string(file)?,
    )
}

pub fn write_sources(data: &Path, browser: &str, sources: &Sources) -> Result<bool> {
    write_if_changed(
        &browser_dir(data, browser).join("sources.json"),
        &jsonfmt::sources_to_string(sources)?,
    )
}

#[derive(Default)]
struct Acc {
    events: u32,
    first: Option<Ref>,
    last: Option<Ref>,
    /// Per source, the `before` and the commit of its last `removed` event, with the event's
    /// position in the replay.
    gone: BTreeMap<String, (Vec<Variant>, Ref, usize)>,
    /// Fallback for flags that vanished without a removal event.
    last_before: Option<(String, Vec<Variant>)>,
}

/// Builds `flags.json`: `heads` are the definitions, comments and definition lines at the ref
/// (active flags only for the latter two), the shards supply
/// history, and `order` is the registry order of source ids. Events are
/// replayed by `positions` (topological index of each commit), as commit dates are not monotonic
/// in old history. Commits without a position (beyond a shallow clone's boundary, so older than
/// every positioned one) come first, in shard order; an empty map means shard order throughout.
/// Fails when the lines of an active flag do not line up with its definitions.
pub fn build_flags(
    browser: &str,
    commit: &str,
    shards: &[Shard],
    heads: &Heads,
    positions: &HashMap<String, usize>,
    order: &[&str],
) -> Result<FlagsFile> {
    let commits: HashMap<&str, &CommitRecord> = shards
        .iter()
        .flat_map(|s| s.commits.iter())
        .map(|c| (c.sha.as_str(), c))
        .collect();
    let ref_of = |sha: &str| -> Ref {
        let c = commits.get(sha);
        Ref {
            commit: sha.to_string(),
            date: c.map(|c| c.date.clone()).unwrap_or_default(),
            version: c.and_then(|c| c.version.clone()),
        }
    };

    let mut replay: Vec<&Event> = shards.iter().flat_map(|s| s.events.iter()).collect();
    replay.sort_by_key(|e| positions.get(&e.commit).map_or(0, |p| p + 1));
    let mut accs: BTreeMap<&str, Acc> = BTreeMap::new();
    for (n, e) in replay.into_iter().enumerate() {
        let acc = accs.entry(&e.flag).or_default();
        acc.events += 1;
        let r = ref_of(&e.commit);
        acc.first.get_or_insert_with(|| r.clone());
        acc.last = Some(r);
        if let Some(before) = &e.before {
            acc.last_before = Some((
                e.from.clone().unwrap_or_else(|| e.source.clone()),
                before.clone(),
            ));
        }
        match e.action {
            Action::Removed => {
                acc.gone.insert(
                    e.source.clone(),
                    (e.before.clone().unwrap_or_default(), ref_of(&e.commit), n),
                );
            }
            Action::Added => {
                acc.gone.remove(&e.source);
            }
            Action::Moved => {
                acc.gone.remove(&e.source);
                if let Some(from) = &e.from {
                    acc.gone.remove(from);
                }
            }
            Action::Changed => {}
        }
    }

    let rank = |s: &str| order.iter().position(|o| *o == s).unwrap_or(usize::MAX);
    let ordered = |defs: BTreeMap<String, Vec<Variant>>| {
        let mut sources: Vec<String> = defs.keys().cloned().collect();
        sources.sort_by(|a, b| (rank(a), a).cmp(&(rank(b), b)));
        (sources, defs)
    };

    let names: std::collections::BTreeSet<&str> = heads
        .defs
        .keys()
        .map(String::as_str)
        .chain(accs.keys().copied())
        .collect();
    let mut flags = Vec::new();
    for name in names {
        let acc = accs.remove(name).unwrap_or_default();
        if let Some(defs) = heads.defs.get(name) {
            let lines = heads.lines.get(name).cloned().unwrap_or_default();
            if let Some(problem) = lines_problem(defs, &lines) {
                bail!("{name}: {problem}");
            }
            let (sources, defs) = ordered(defs.clone());
            flags.push(FlagRecord {
                name: name.to_string(),
                status: Status::Active,
                sources,
                defs,
                first: acc.first,
                last: acc.last,
                removed: None,
                events: acc.events,
                doc: heads.docs.get(name).cloned().unwrap_or_default(),
                lines,
            });
        } else {
            // The removal that emptied the last source, not merely the last event.
            let removed = acc
                .gone
                .values()
                .max_by_key(|(_, _, n)| *n)
                .map(|(_, r, _)| r.clone())
                .or_else(|| acc.last.clone());
            let mut defs: BTreeMap<String, Vec<Variant>> =
                acc.gone.into_iter().map(|(s, (d, _, _))| (s, d)).collect();
            if defs.is_empty()
                && let Some((source, before)) = acc.last_before
            {
                defs.insert(source, before);
            }
            if defs.is_empty() {
                continue;
            }
            let (sources, defs) = ordered(defs);
            flags.push(FlagRecord {
                name: name.to_string(),
                status: Status::Removed,
                sources,
                defs,
                first: acc.first,
                removed,
                last: acc.last,
                events: acc.events,
                doc: BTreeMap::new(),
                lines: BTreeMap::new(),
            });
        }
    }
    Ok(FlagsFile {
        schema: SCHEMA_VERSION,
        browser: browser.to_string(),
        commit: commit.to_string(),
        flags,
    })
}

/// Why `lines` does not line up with `defs` (a source without definitions, or a different
/// number of lines than variants).
pub fn lines_problem(
    defs: &BTreeMap<String, Vec<Variant>>,
    lines: &BTreeMap<String, Vec<u32>>,
) -> Option<String> {
    for (source, ls) in lines {
        let Some(variants) = defs.get(source) else {
            return Some(format!("lines for `{source}`, which has no definitions"));
        };
        if ls.len() != variants.len() {
            return Some(format!(
                "{} lines for {} variants in `{source}`",
                ls.len(),
                variants.len()
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/data")
    }

    fn variant(value: &str) -> Variant {
        Variant {
            when: None,
            value: value.into(),
            ty: "bool".into(),
            kind: None,
            locked: false,
            sticky: false,
            mirror: None,
            meta: BTreeMap::new(),
        }
    }

    fn commit(sha: &str, date: &str) -> CommitRecord {
        CommitRecord {
            sha: sha.into(),
            date: date.into(),
            subject: String::new(),
            bugs: vec![],
            revision: None,
            version: None,
            position: None,
            backout: false,
            reverts: vec![],
            events: 99,
        }
    }

    fn added(commit: &str, flag: &str, source: &str) -> Event {
        Event {
            commit: commit.into(),
            flag: flag.into(),
            source: source.into(),
            action: Action::Added,
            from: None,
            before: None,
            after: Some(vec![variant("true")]),
            changes: None,
        }
    }

    #[test]
    fn shard_path_uses_iso_year_directory() {
        assert_eq!(
            shard_path(Path::new("data"), "firefox", "2020-W53"),
            Path::new("data/firefox/events/2020/2020-W53.json")
        );
    }

    struct MergeCase {
        name: &'static str,
        existing: Vec<Event>,
        incoming: Vec<Event>,
        want: Vec<(&'static str, &'static str, &'static str)>,
    }

    #[test]
    fn merge_dedupes_sorts_and_counts() {
        let commits = vec![
            commit("bb", "2023-09-19T00:00:00Z"),
            commit("aa", "2023-09-18T00:00:00Z"),
        ];
        let cases = [
            MergeCase {
                name: "sorted by commit date before flag",
                existing: vec![],
                incoming: vec![
                    added("bb", "a.flag", "all-js"),
                    added("aa", "z.flag", "all-js"),
                    added("aa", "m.flag", "firefox-js"),
                ],
                want: vec![
                    ("aa", "m.flag", "firefox-js"),
                    ("aa", "z.flag", "all-js"),
                    ("bb", "a.flag", "all-js"),
                ],
            },
            MergeCase {
                name: "duplicates collapse",
                existing: vec![added("aa", "m.flag", "all-js")],
                incoming: vec![
                    added("aa", "m.flag", "all-js"),
                    added("bb", "m.flag", "all-js"),
                ],
                want: vec![("aa", "m.flag", "all-js"), ("bb", "m.flag", "all-js")],
            },
            MergeCase {
                name: "same flag in two sources is not a duplicate",
                existing: vec![],
                incoming: vec![added("aa", "m", "firefox-js"), added("aa", "m", "all-js")],
                want: vec![("aa", "m", "all-js"), ("aa", "m", "firefox-js")],
            },
        ];
        for case in cases {
            let existing = Shard {
                schema: 1,
                browser: "firefox".into(),
                week: "2023-W38".into(),
                commits: commits.clone(),
                events: case.existing,
            };
            let shard = merge_shard(
                Some(existing),
                "firefox",
                "2023-W38",
                commits.clone(),
                case.incoming,
            );
            let got: Vec<_> = shard
                .events
                .iter()
                .map(|e| (e.commit.as_str(), e.flag.as_str(), e.source.as_str()))
                .collect();
            assert_eq!(got, case.want, "{}", case.name);
            assert_eq!(shard.commits[0].sha, "aa", "{}", case.name);
            for c in &shard.commits {
                let n = shard.events.iter().filter(|e| e.commit == c.sha).count();
                assert_eq!(c.events as usize, n, "{}", case.name);
            }
        }
    }

    #[test]
    fn merge_is_idempotent_and_order_independent() {
        let commits = vec![commit("aa", "2023-09-18T00:00:00Z")];
        let events = vec![added("aa", "a", "all-js"), added("aa", "b", "all-js")];
        let once = merge_shard(None, "firefox", "2023-W38", commits.clone(), events.clone());
        let reversed: Vec<_> = events.into_iter().rev().collect();
        let twice = merge_shard(Some(once.clone()), "firefox", "2023-W38", commits, reversed);
        assert_eq!(once, twice);
    }

    #[test]
    fn merge_reproduces_fixture_shards() {
        for file in shard_files(&fixtures(), "firefox").unwrap() {
            let shard = read_shard(&file).unwrap().unwrap();
            let mut events = shard.events.clone();
            events.reverse();
            let mut commits = shard.commits.clone();
            commits.reverse();
            let merged = merge_shard(None, "firefox", &shard.week, commits, events);
            assert_eq!(merged, shard, "{}", file.display());
        }
    }

    #[test]
    fn build_flags_reproduces_fixture_flags() {
        let data = fixtures();
        let want = read_flags(&data, "firefox").unwrap().unwrap();
        let shards = read_shards(&data, "firefox").unwrap();
        let active = || want.flags.iter().filter(|f| f.status == Status::Active);
        let heads = Heads {
            defs: active().map(|f| (f.name.clone(), f.defs.clone())).collect(),
            docs: active()
                .filter(|f| !f.doc.is_empty())
                .map(|f| (f.name.clone(), f.doc.clone()))
                .collect(),
            lines: active()
                .filter(|f| !f.lines.is_empty())
                .map(|f| (f.name.clone(), f.lines.clone()))
                .collect(),
        };
        assert!(!heads.docs.is_empty(), "fixtures should contain a doc");
        assert!(!heads.lines.is_empty(), "fixtures should contain lines");
        let spec = crate::browsers::get("firefox").unwrap();
        let got = build_flags(
            "firefox",
            &want.commit,
            &shards,
            &heads,
            &HashMap::new(),
            &spec.source_ids(),
        )
        .unwrap();
        assert_eq!(
            jsonfmt::flags_to_string(&got).unwrap(),
            jsonfmt::flags_to_string(&want).unwrap()
        );
    }

    #[test]
    fn build_flags_removed_flag_keeps_last_removal_defs() {
        let mut gone = added("bb", "f", "all-js");
        gone.action = Action::Removed;
        gone.before = Some(vec![variant("true")]);
        gone.after = None;
        let shard = merge_shard(
            None,
            "firefox",
            "2023-W38",
            vec![
                commit("aa", "2023-09-18T00:00:00Z"),
                commit("bb", "2023-09-19T00:00:00Z"),
            ],
            vec![added("aa", "f", "all-js"), gone],
        );
        let flags = build_flags(
            "firefox",
            "cc",
            &[shard],
            &Heads::default(),
            &HashMap::new(),
            &["all-js"],
        )
        .unwrap();
        let f = &flags.flags[0];
        assert_eq!(f.status, Status::Removed);
        assert!(f.lines.is_empty());
        assert_eq!(f.sources, vec!["all-js"]);
        assert_eq!(f.removed.as_ref().unwrap().commit, "bb");
        assert_eq!(f.first.as_ref().unwrap().commit, "aa");
        assert_eq!(f.events, 2);
    }

    fn removed(commit: &str, flag: &str, source: &str) -> Event {
        Event {
            action: Action::Removed,
            before: Some(vec![variant("true")]),
            after: None,
            ..added(commit, flag, source)
        }
    }

    #[test]
    fn build_flags_uses_topological_order_when_dates_are_not_monotonic() {
        struct Case {
            name: &'static str,
            /// `(sha, date, topological position)`.
            commits: &'static [(&'static str, &'static str, usize)],
            events: fn() -> Vec<Event>,
            first: &'static str,
            last: &'static str,
            removed: &'static str,
        }
        let cases = [
            Case {
                name: "removal has an older date than the addition it follows",
                commits: &[
                    ("add", "2020-01-02T00:00:00Z", 0),
                    ("rm", "2020-01-01T00:00:00Z", 1),
                ],
                events: || vec![added("add", "f", "a"), removed("rm", "f", "a")],
                first: "add",
                last: "rm",
                removed: "rm",
            },
            Case {
                name: "removed from the last source, not merely the last event",
                commits: &[
                    ("add-a", "2020-01-01T00:00:00Z", 0),
                    ("add-b", "2020-01-02T00:00:00Z", 1),
                    ("rm-b", "2020-01-04T00:00:00Z", 2),
                    ("rm-a", "2020-01-03T00:00:00Z", 3),
                ],
                events: || {
                    vec![
                        added("add-a", "f", "a"),
                        added("add-b", "f", "b"),
                        removed("rm-b", "f", "b"),
                        removed("rm-a", "f", "a"),
                    ]
                },
                first: "add-a",
                last: "rm-a",
                removed: "rm-a",
            },
        ];
        for c in cases {
            let commits = c.commits.iter().map(|(s, d, _)| commit(s, d)).collect();
            let shard = merge_shard(None, "firefox", "2020-W01", commits, (c.events)());
            let positions: HashMap<String, usize> = c
                .commits
                .iter()
                .map(|(s, _, p)| ((*s).to_string(), *p))
                .collect();
            let flags = build_flags(
                "firefox",
                "cc",
                &[shard],
                &Heads::default(),
                &positions,
                &["a", "b"],
            )
            .unwrap();
            let f = &flags.flags[0];
            assert_eq!(f.status, Status::Removed, "{}", c.name);
            assert_eq!(f.first.as_ref().unwrap().commit, c.first, "{}", c.name);
            assert_eq!(f.last.as_ref().unwrap().commit, c.last, "{}", c.name);
            assert_eq!(f.removed.as_ref().unwrap().commit, c.removed, "{}", c.name);
        }
    }

    #[test]
    fn build_flags_replays_commits_beyond_a_shallow_boundary_first() {
        let old = merge_shard(
            None,
            "firefox",
            "2011-W12",
            vec![commit("add", "2011-03-21T00:00:00Z")],
            vec![added("add", "f", "a")],
        );
        let new = merge_shard(
            None,
            "firefox",
            "2026-W50",
            vec![commit("rm", "2026-12-08T00:00:00Z")],
            vec![removed("rm", "f", "a")],
        );
        // Only the commit inside the shallow clone has a position.
        let positions = HashMap::from([("rm".to_string(), 0)]);
        let flags = build_flags(
            "firefox",
            "cc",
            &[old, new],
            &Heads::default(),
            &positions,
            &["a"],
        )
        .unwrap();
        let f = &flags.flags[0];
        assert_eq!(f.first.as_ref().unwrap().commit, "add");
        assert_eq!(f.last.as_ref().unwrap().commit, "rm");
        assert_eq!(f.status, Status::Removed);
    }

    #[test]
    fn build_flags_active_flag_has_no_removal() {
        let shard = merge_shard(
            None,
            "firefox",
            "2020-W01",
            vec![
                commit("add", "2020-01-02T00:00:00Z"),
                commit("rm", "2020-01-01T00:00:00Z"),
            ],
            vec![added("add", "f", "a"), removed("rm", "f", "b")],
        );
        let heads = Heads {
            defs: BTreeMap::from([(
                "f".to_string(),
                BTreeMap::from([("a".to_string(), vec![variant("true")])]),
            )]),
            ..Default::default()
        };
        let positions = HashMap::from([("add".to_string(), 0), ("rm".to_string(), 1)]);
        let flags =
            build_flags("firefox", "cc", &[shard], &heads, &positions, &["a", "b"]).unwrap();
        let f = &flags.flags[0];
        assert_eq!(f.status, Status::Active);
        assert!(f.removed.is_none());
        assert!(f.lines.is_empty());
    }

    #[test]
    fn build_flags_rejects_misaligned_lines() {
        struct Case {
            name: &'static str,
            lines: &'static [(&'static str, &'static [u32])],
            ok: bool,
        }
        let cases = [
            Case {
                name: "aligned",
                lines: &[("a", &[7])],
                ok: true,
            },
            Case {
                name: "length differs",
                lines: &[("a", &[7, 8])],
                ok: false,
            },
            Case {
                name: "source without defs",
                lines: &[("a", &[7]), ("b", &[9])],
                ok: false,
            },
        ];
        for c in cases {
            let heads = Heads {
                defs: BTreeMap::from([(
                    "f".to_string(),
                    BTreeMap::from([("a".to_string(), vec![variant("true")])]),
                )]),
                lines: BTreeMap::from([(
                    "f".to_string(),
                    c.lines
                        .iter()
                        .map(|(s, l)| ((*s).into(), l.to_vec()))
                        .collect(),
                )]),
                ..Default::default()
            };
            let got = build_flags("firefox", "cc", &[], &heads, &HashMap::new(), &["a", "b"]);
            assert_eq!(got.is_ok(), c.ok, "{}", c.name);
            if let Ok(flags) = got {
                assert_eq!(flags.flags[0].lines.len(), 1, "{}", c.name);
            }
        }
    }

    #[test]
    fn write_if_changed_skips_identical_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x/y.json");
        assert!(write_if_changed(&path, "a\n").unwrap());
        assert!(!write_if_changed(&path, "a\n").unwrap());
        assert!(write_if_changed(&path, "b\n").unwrap());
    }
}
