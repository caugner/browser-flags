//! Runs the Blink parsers against a real Chromium checkout. Skipped unless `CHROMIUM_REPO` is
//! set. Set `GIT_NO_LAZY_FETCH=1` for git on a partial clone (done here for the children).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

use browser_flags::parse::about_flags::parse_with as parse_about_flags;
use browser_flags::parse::blink::{parse_in_with, parse_json5_with};
use browser_flags::parse::flag_descriptions::parse as parse_descriptions;
use browser_flags::parse::flag_metadata::{parse_list_with, parse_metadata_with};
use regex::Regex;

const BLINK: &str = "third_party/blink/renderer/platform/runtime_enabled_features.json5";
const WEBKIT: &str = "third_party/WebKit/Source/platform/runtime_enabled_features.json5";
const WEBKIT_CAMEL: &str = "third_party/WebKit/Source/platform/RuntimeEnabledFeatures.json5";
const IN_FILE: &str = "third_party/WebKit/Source/platform/RuntimeEnabledFeatures.in";
const JSON5_PATHS: [&str; 3] = [BLINK, WEBKIT, WEBKIT_CAMEL];

fn repo() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("CHROMIUM_REPO")?);
    (p.join(".git").exists() || p.join("HEAD").exists()).then_some(p)
}

fn git_cmd(repo: &PathBuf) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(repo).env("GIT_NO_LAZY_FETCH", "1");
    c
}

fn try_blob(repo: &PathBuf, rev: &str, path: &str) -> Option<String> {
    let out = git_cmd(repo)
        .args(["cat-file", "blob", &format!("{rev}:{path}")])
        .output()
        .expect("git runs");
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn blob(repo: &PathBuf, rev: &str, path: &str) -> String {
    try_blob(repo, rev, path).unwrap_or_else(|| panic!("{rev}:{path} is not available"))
}

/// The newest revision whose blob is local: in a partial clone the newest blobs of
/// `origin/main` may be missing (lazy fetch is off).
fn head_blob(repo: &PathBuf) -> (&'static str, String) {
    ["origin/main", "HEAD", "cd35c5a14d26b"]
        .into_iter()
        .find_map(|rev| Some((rev, try_blob(repo, rev, BLINK)?)))
        .expect("a recent revision of the file is local")
}

/// One `git cat-file --batch` process for thousands of blobs.
struct Batch {
    child: std::process::Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Batch {
    fn new(repo: &PathBuf) -> Self {
        let mut child = git_cmd(repo)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("git runs");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Batch {
            child,
            stdin,
            stdout,
        }
    }

    fn get(&mut self, spec: &str) -> Option<String> {
        writeln!(self.stdin, "{spec}").unwrap();
        self.stdin.flush().unwrap();
        let mut header = String::new();
        self.stdout.read_line(&mut header).unwrap();
        let mut parts = header.split_whitespace();
        let size: usize = match (parts.next(), parts.next(), parts.next()) {
            (Some(_), Some("blob"), Some(n)) => n.parse().unwrap(),
            (_, Some("missing"), _) | (_, Some("tree" | "commit" | "tag"), _) => return None,
            _ => panic!("unexpected cat-file header {header:?}"),
        };
        let mut buf = vec![0; size + 1];
        self.stdout.read_exact(&mut buf).unwrap();
        buf.truncate(size);
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `(platform or None, status)` pairs of a feature, from the oracle's view of `status`.
fn oracle_statuses(entry: &serde_json::Value) -> BTreeSet<(Option<String>, String)> {
    match entry.get("status") {
        None => BTreeSet::from([(None, String::new())]),
        Some(serde_json::Value::String(s)) => BTreeSet::from([(None, s.clone())]),
        Some(serde_json::Value::Object(m)) => {
            let mut set = BTreeSet::new();
            for (k, v) in m {
                let v = v.as_str().expect("status values are strings").to_string();
                if k == "default" {
                    set.insert((None, v));
                } else {
                    set.insert((Some(format!("platform={k}")), v));
                }
            }
            if !m.contains_key("default") {
                set.insert((None, String::new()));
            }
            set
        }
        Some(other) => panic!("unexpected status {other}"),
    }
}

#[test]
fn head_matches_json5_crate() {
    let Some(repo) = repo() else { return };
    let (rev, text) = head_blob(&repo);

    let started = Instant::now();
    let out = parse_json5_with(&text, true);
    eprintln!(
        "{rev}: {} features parsed in {:?}",
        out.prefs.len(),
        started.elapsed()
    );
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);

    let oracle: serde_json::Value = json5::from_str(&text).expect("json5 crate parses HEAD");
    let data = oracle["data"].as_array().expect("data array");
    let names: BTreeSet<&str> = data.iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), data.len(), "names are unique at HEAD");
    assert_eq!(out.prefs.len(), data.len());

    let lines: Vec<&str> = text.lines().collect();
    for entry in data {
        let name = entry["name"].as_str().unwrap();
        let got: BTreeSet<(Option<String>, String)> = out.prefs[name]
            .iter()
            .map(|v| (v.when.clone(), v.value.clone()))
            .collect();
        assert_eq!(got, oracle_statuses(entry), "{name}");

        let keys: BTreeSet<&str> = entry
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|k| !matches!(*k, "name" | "status"))
            .collect();
        for v in &out.prefs[name] {
            assert_eq!(
                v.meta.keys().map(String::as_str).collect::<BTreeSet<_>>(),
                keys,
                "{name}"
            );
        }

        for l in &out.lines[name] {
            let line = lines[*l as usize - 1];
            assert!(
                line.contains("name:") && line.contains(name),
                "{name}: line {l}: {line}"
            );
        }
    }
    eprintln!(
        "HEAD: {} docs, {} features with per-platform status",
        out.docs.len(),
        out.prefs.values().filter(|vs| vs.len() > 1).count()
    );
}

#[test]
fn format_changes_produce_no_difference() {
    let Some(repo) = repo() else { return };

    // `.in` to json5 conversion.
    let old = parse_in_with(&blob(&repo, "5821741047894~1", IN_FILE), false);
    let new = parse_json5_with(
        &blob(
            &repo,
            "5821741047894",
            "third_party/WebKit/Source/platform/RuntimeEnabledFeatures.json5",
        ),
        false,
    );
    eprintln!(
        "5821741047894: {} -> {} features, warnings {:?} / {:?}",
        old.prefs.len(),
        new.prefs.len(),
        old.warnings,
        new.warnings
    );
    assert!(new.warnings.is_empty(), "{:?}", new.warnings);
    assert_eq!(old.prefs, new.prefs);

    // WebKit to blink move.
    let old = parse_json5_with(&blob(&repo, "0aee4434a4dba~1", WEBKIT), false);
    let new = parse_json5_with(&blob(&repo, "0aee4434a4dba", BLINK), false);
    assert!(old.warnings.is_empty() && new.warnings.is_empty());
    assert_eq!(old.prefs, new.prefs);
}

#[test]
fn css_pseudo_has_history() {
    let Some(repo) = repo() else { return };
    struct Case {
        rev: &'static str,
        want: Option<&'static str>,
    }
    let cases = [
        Case {
            rev: "1b3a56de114a9",
            want: Some("test"),
        },
        Case {
            rev: "b575df2582d8c",
            want: Some("experimental"),
        },
        Case {
            rev: "6fab0635006e8",
            want: Some("stable"),
        },
        Case {
            rev: "590bea0b41335",
            want: None,
        },
    ];
    for c in cases {
        let out = parse_json5_with(&blob(&repo, c.rev, BLINK), false);
        assert!(out.warnings.is_empty(), "{}: {:?}", c.rev, out.warnings);
        let got = out
            .prefs
            .get("CSSPseudoHas")
            .map(|vs| vs.iter().map(|v| v.value.as_str()).collect::<Vec<_>>());
        assert_eq!(got, c.want.map(|w| vec![w]), "{}", c.rev);
    }
}

#[test]
fn every_json5_revision_parses() {
    let Some(repo) = repo() else { return };
    let mut args = vec!["log", "origin/main", "--format=%H", "--"];
    args.extend(JSON5_PATHS);
    let out = git_cmd(&repo).args(args).output().expect("git runs");
    assert!(out.status.success());
    let revs: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(String::from)
        .collect();
    assert!(revs.len() > 5000, "{} revisions", revs.len());

    let mut batch = Batch::new(&repo);
    let started = Instant::now();
    let mut parsed = 0;
    let mut with_warnings = 0;
    let mut empty = 0;
    let mut warning_kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut max_features = 0;
    for rev in &revs {
        let Some(text) = JSON5_PATHS
            .iter()
            .find_map(|p| batch.get(&format!("{rev}:{p}")))
        else {
            continue;
        };
        parsed += 1;
        let out = parse_json5_with(&text, false);
        max_features = max_features.max(out.prefs.len());
        if out.prefs.is_empty() {
            empty += 1;
        }
        if !out.warnings.is_empty() {
            with_warnings += 1;
            for w in &out.warnings {
                // Keep the message, drop the line number.
                let kind = w.split_once(": ").map_or(w.as_str(), |(_, m)| m);
                let kind = kind.split('`').next().unwrap_or(kind).to_string();
                *warning_kinds.entry(kind).or_default() += 1;
            }
        }
    }
    eprintln!(
        "{} revisions listed, {parsed} blobs parsed in {:?}, {with_warnings} with warnings, \
         {empty} without features, at most {max_features} features",
        revs.len(),
        started.elapsed()
    );
    eprintln!("warning kinds: {warning_kinds:?}");
    assert!(parsed > 5000);
}

const PINNED: &str = "2ae37fe3727a2";
const ABOUT: &str = "chrome/browser/about_flags.cc";
const LABS: &str = "chrome/browser/labs.cc";
const METADATA: &str = "chrome/browser/flag-metadata.json";
const NEVER_EXPIRE: &str = "chrome/browser/flag-never-expire-list.json";
const DESCRIPTIONS_H: &str = "chrome/browser/flag_descriptions.h";
const DESCRIPTIONS_CC: &str = "chrome/browser/flag_descriptions.cc";

/// Independent oracle for the entry names of the main table: entry lines of the form
/// `{"name",` or `{symbol,` between the table opening and the first `};`, with symbols
/// resolved through single-pattern `char kX[] = "...";` definitions of the same file.
/// Unresolved symbols stay raw, as in the parser.
fn about_flags_oracle(text: &str) -> BTreeSet<String> {
    let table = Regex::new(r"(?m)^[^\n]*\b(?:kFeatureEntries|kExperiments)\[\]\s*=\s*\{").unwrap();
    let start = table.find(text).expect("table opening").end();
    let end = start + text[start..].find("\n};").expect("table end");
    let region = &text[start..end];
    let lits = Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap();
    let concat = |s: &str| -> String { lits.captures_iter(s).map(|l| l[1].to_string()).collect() };
    let defs: BTreeMap<String, String> =
        Regex::new(r#"(?s)(?:constexpr|const) char (k\w+)\[\]\s*=\s*((?:"(?:[^"\\]|\\.)*"\s*)+);"#)
            .unwrap()
            .captures_iter(text)
            .map(|c| (c[1].to_string(), concat(&c[2])))
            .collect();
    let entry = Regex::new(
        r#"(?m)^[ \t]*\{\s*(?://[^\n]*\n\s*)*(?:((?:"(?:[^"\\]|\\.)*"\s*)+)|([A-Za-z_][\w:]*))\s*,"#,
    )
    .unwrap();
    entry
        .captures_iter(region)
        .map(|c| match (c.get(1), c.get(2)) {
            (Some(lit), _) => concat(lit.as_str()),
            (_, Some(sym)) => {
                let key = sym.as_str().rsplit("::").next().unwrap();
                defs.get(key)
                    .cloned()
                    .unwrap_or_else(|| sym.as_str().to_string())
            }
            _ => unreachable!(),
        })
        .collect()
}

/// Warnings other than a symbolic name that is defined in another file (expected, and frequent).
fn structural(warnings: &[String]) -> Vec<&String> {
    warnings
        .iter()
        .filter(|w| !w.starts_with("unresolved symbolic flag name"))
        .collect()
}

#[test]
fn about_flags_head_matches_oracle() {
    let Some(repo) = repo() else { return };
    let text = blob(&repo, PINNED, ABOUT);

    let started = Instant::now();
    let out = parse_about_flags(&text, true);
    let elapsed = started.elapsed();
    let variants: usize = out.prefs.values().map(Vec::len).sum();
    let symbolic = out.prefs.keys().filter(|n| n.contains("::")).count();
    eprintln!(
        "{PINNED}: {} flags, {variants} variants, {symbolic} unresolved symbols, {} warnings, \
         {} bytes in {elapsed:?}",
        out.prefs.len(),
        out.warnings.len(),
        text.len()
    );
    eprintln!("warnings: {:?}", out.warnings);

    let oracle = about_flags_oracle(&text);
    let got: BTreeSet<String> = out.prefs.keys().cloned().collect();
    assert_eq!(
        got.difference(&oracle).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "parsed but not in oracle"
    );
    assert_eq!(
        oracle.difference(&got).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "in oracle but not parsed"
    );
    assert!(out.prefs.len() > 1400, "{} flags", out.prefs.len());
    // Only symbols that are defined elsewhere stay unresolved (about 3 at HEAD).
    assert!(out.warnings.len() <= 10, "{:?}", out.warnings);

    let v = &out.prefs["enable-experimental-web-platform-features"];
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].ty, "SINGLE_VALUE_TYPE");
    assert_eq!(v[0].value, "kOsAll");
    assert_eq!(
        v[0].meta["switch"],
        "switches::kEnableExperimentalWebPlatformFeatures"
    );
    assert_eq!(
        out.doc_refs["enable-experimental-web-platform-features"],
        (
            "kExperimentalWebPlatformFeaturesName".to_string(),
            "kExperimentalWebPlatformFeaturesDescription".to_string()
        )
    );
    let zero_copy = &out.prefs["zero-copy-video-capture"];
    assert_eq!(zero_copy.len(), 3, "{zero_copy:?}");
    assert_eq!(
        zero_copy
            .iter()
            .map(|v| v.when.clone())
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    assert!(out.prefs.contains_key("enable-webgpu-developer-features"));

    let lines: Vec<&str> = text.lines().collect();
    for (name, ls) in &out.lines {
        if name.contains("::") {
            continue;
        }
        for l in ls {
            // A symbolic name is resolved, so the line holds the symbol instead.
            let line = lines[*l as usize - 1];
            assert!(
                line.contains(name.as_str()) || line.trim_start().starts_with("{k"),
                "{name}: line {l}: {line}"
            );
        }
    }
}

#[test]
fn flag_metadata_head_matches_json5_crate() {
    let Some(repo) = repo() else { return };
    for (path, is_list) in [(METADATA, false), (NEVER_EXPIRE, true)] {
        let text = blob(&repo, PINNED, path);
        let started = Instant::now();
        let out = if is_list {
            parse_list_with(&text, true)
        } else {
            parse_metadata_with(&text, true)
        };
        eprintln!(
            "{path}: {} flags in {:?}, warnings {:?}",
            out.prefs.len(),
            started.elapsed(),
            out.warnings
        );
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let oracle: serde_json::Value = json5::from_str(&text).expect("json5 crate parses");
        let items = oracle.as_array().expect("top-level array");
        let want: BTreeMap<String, String> = items
            .iter()
            .map(|e| {
                if is_list {
                    (e.as_str().unwrap().to_string(), "true".to_string())
                } else {
                    let m = e["expiry_milestone"]
                        .as_i64()
                        .map_or(String::new(), |n| n.to_string());
                    (e["name"].as_str().unwrap().to_string(), m)
                }
            })
            .collect();
        let got: BTreeMap<String, String> = out
            .prefs
            .iter()
            .map(|(k, v)| (k.clone(), v[0].value.clone()))
            .collect();
        assert_eq!(got, want, "{path}");
        assert_eq!(want.len(), items.len(), "{path}: names are unique");
        let lines: Vec<&str> = text.lines().collect();
        for (name, ls) in &out.lines {
            assert!(
                lines[ls[0] as usize - 1].contains(name.as_str()),
                "{path}: {name}"
            );
        }
    }
}

#[test]
fn flag_descriptions_resolve_head_doc_refs() {
    let Some(repo) = repo() else { return };
    let about = parse_about_flags(&blob(&repo, PINNED, ABOUT), false);
    let mut symbols = BTreeMap::new();
    for path in [DESCRIPTIONS_H, DESCRIPTIONS_CC] {
        if let Some(text) = try_blob(&repo, PINNED, path) {
            let started = Instant::now();
            let found = parse_descriptions(&text);
            eprintln!("{path}: {} symbols in {:?}", found.len(), started.elapsed());
            for (k, v) in found {
                symbols.entry(k).or_insert(v);
            }
        }
    }
    // Symbols qualified with another namespace live in other files.
    let (local, foreign): (Vec<_>, Vec<_>) = about
        .doc_refs
        .iter()
        .partition(|(_, (n, d))| !n.contains("::") && !d.contains("::"));
    let mut resolved = 0;
    let mut missing = Vec::new();
    for (flag, (name, desc)) in &local {
        if symbols.contains_key(name) && symbols.contains_key(desc) {
            resolved += 1;
        } else {
            missing.push(flag.as_str());
        }
    }
    let total = local.len();
    eprintln!(
        "{resolved} of {total} local doc_refs resolve (unresolved: {missing:?}); {} refs in other namespaces; {} flags without doc_refs",
        foreign.len(),
        about.prefs.len() - about.doc_refs.len()
    );
    assert!(total > 1400);
    assert!(resolved * 100 >= total * 99, "{resolved} of {total}");
}

#[test]
fn about_flags_history_warning_ratio() {
    let Some(repo) = repo() else { return };
    let out = git_cmd(&repo)
        .args(["log", PINNED, "--format=%H", "--", ABOUT, LABS])
        .output()
        .expect("git runs");
    assert!(out.status.success());
    let revs: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(String::from)
        .collect();
    assert!(revs.len() > 10000, "{} revisions", revs.len());
    let step: usize = std::env::var("ABOUT_FLAGS_STEP")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(25);

    let mut batch = Batch::new(&repo);
    let started = Instant::now();
    let (mut parsed, mut with_warnings, mut empty, mut bytes) = (0, 0, 0, 0usize);
    let (mut with_unresolved, mut unresolved_total) = (0, 0usize);
    let (mut oracle_checked, mut oracle_mismatches) = (0, Vec::<String>::new());
    let mut kinds: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut parse_time = std::time::Duration::ZERO;
    for rev in revs.iter().step_by(step) {
        let Some(text) = [ABOUT, LABS]
            .iter()
            .find_map(|p| batch.get(&format!("{rev}:{p}")))
        else {
            continue;
        };
        parsed += 1;
        bytes += text.len();
        let t = Instant::now();
        let out = parse_about_flags(&text, false);
        parse_time += t.elapsed();
        if parsed % 5 == 0 {
            oracle_checked += 1;
            let got: BTreeSet<String> = out.prefs.keys().cloned().collect();
            let want = about_flags_oracle(&text);
            if got != want {
                oracle_mismatches.push(format!(
                    "{rev}: parsed-only {:?}, oracle-only {:?}",
                    got.difference(&want).take(3).collect::<Vec<_>>(),
                    want.difference(&got).take(3).collect::<Vec<_>>()
                ));
            }
        }
        if out.prefs.is_empty() {
            empty += 1;
            kinds
                .entry("EMPTY".to_string())
                .or_insert((0, rev.clone()))
                .0 += 1;
        }
        let unresolved = out.warnings.len() - structural(&out.warnings).len();
        if unresolved > 0 {
            with_unresolved += 1;
            unresolved_total += unresolved;
        }
        if !structural(&out.warnings).is_empty() {
            with_warnings += 1;
            for w in structural(&out.warnings) {
                let kind = w.split_once(": ").map_or(w.as_str(), |(_, m)| m);
                let kind: String = kind
                    .split('`')
                    .next()
                    .unwrap_or(kind)
                    .chars()
                    .take(60)
                    .collect();
                kinds.entry(kind).or_insert((0, rev.clone())).0 += 1;
            }
        }
    }
    eprintln!(
        "{parsed} sampled blobs (every {step}th of {}), {with_warnings} with structural warnings, \
         {with_unresolved} with unresolved symbolic names ({unresolved_total} in total), {empty} \
         without flags, {bytes} bytes parsed in {parse_time:?} ({:.0} MB/s), total {:?}",
        revs.len(),
        bytes as f64 / 1e6 / parse_time.as_secs_f64(),
        started.elapsed()
    );
    eprintln!("warning kinds (count, first revision): {kinds:#?}");
    eprintln!(
        "name set equals the oracle in {} of {oracle_checked} checked blobs: {oracle_mismatches:#?}",
        oracle_checked - oracle_mismatches.len()
    );
    assert!(oracle_mismatches.is_empty(), "{oracle_mismatches:#?}");
    assert!(parsed > 100);
    assert_eq!(empty, 0);
    assert!(with_warnings * 20 <= parsed, "{with_warnings} of {parsed}");
}

#[test]
fn flag_metadata_history_matches_json5_crate() {
    let Some(repo) = repo() else { return };
    let mut batch = Batch::new(&repo);
    for (path, is_list, step) in [(METADATA, false, 20usize), (NEVER_EXPIRE, true, 3)] {
        let out = git_cmd(&repo)
            .args(["log", PINNED, "--format=%H", "--", path])
            .output()
            .expect("git runs");
        let revs: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(String::from)
            .collect();
        let (mut checked, mut bytes) = (0, 0usize);
        let mut parse_time = std::time::Duration::ZERO;
        for rev in revs.iter().step_by(step) {
            let Some(text) = batch.get(&format!("{rev}:{path}")) else {
                continue;
            };
            let t = Instant::now();
            let out = if is_list {
                parse_list_with(&text, false)
            } else {
                parse_metadata_with(&text, false)
            };
            parse_time += t.elapsed();
            checked += 1;
            bytes += text.len();
            assert!(out.warnings.is_empty(), "{rev}:{path}: {:?}", out.warnings);
            let oracle: serde_json::Value = json5::from_str(&text).expect("json5 crate parses");
            let want: BTreeSet<&str> = oracle
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e.as_str().or_else(|| e["name"].as_str()).unwrap())
                .collect();
            let got: BTreeSet<&str> = out.prefs.keys().map(String::as_str).collect();
            assert_eq!(got, want, "{rev}:{path}");
        }
        eprintln!(
            "{path}: {checked} of {} revisions checked against the json5 crate, {bytes} bytes \
             parsed in {parse_time:?}",
            revs.len()
        );
        assert!(checked > 10);
    }
}

#[test]
fn about_flags_era_boundaries() {
    let Some(repo) = repo() else { return };
    struct Case {
        rev: &'static str,
        flag: &'static str,
        ty: &'static str,
    }
    let cases = [
        Case {
            rev: "148b9262ade2a",
            flag: "vertical-tabs",
            ty: "SINGLE_VALUE_TYPE",
        },
        Case {
            rev: "554b706e0965c",
            flag: "expose-for-tabs",
            ty: "SINGLE_VALUE_TYPE",
        },
        Case {
            rev: "2e5bc2abc5993",
            flag: "ignore-gpu-blacklist",
            ty: "SINGLE_VALUE_TYPE",
        },
        Case {
            rev: "f5de69bdf1d35",
            flag: "ignore-gpu-blacklist",
            ty: "SINGLE_VALUE_TYPE",
        },
    ];
    for c in cases {
        let text = try_blob(&repo, c.rev, ABOUT)
            .or_else(|| try_blob(&repo, c.rev, LABS))
            .unwrap_or_else(|| panic!("{} is not available", c.rev));
        let out = parse_about_flags(&text, false);
        eprintln!(
            "{}: {} flags, warnings {:?}",
            c.rev,
            out.prefs.len(),
            out.warnings
        );
        assert!(
            structural(&out.warnings).is_empty(),
            "{}: {:?}",
            c.rev,
            out.warnings
        );
        let v = out
            .prefs
            .get(c.flag)
            .unwrap_or_else(|| panic!("{}: {} missing", c.rev, c.flag));
        assert!(v.iter().all(|v| v.ty == c.ty), "{}: {v:?}", c.rev);
    }
}
