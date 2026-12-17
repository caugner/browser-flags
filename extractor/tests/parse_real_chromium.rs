//! Runs the Blink parsers against a real Chromium checkout. Skipped unless `CHROMIUM_REPO` is
//! set. Set `GIT_NO_LAZY_FETCH=1` for git on a partial clone (done here for the children).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

use browser_flags::parse::blink::{parse_in_with, parse_json5_with};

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
