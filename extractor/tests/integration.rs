//! End to end on a synthetic git repository (see `build_repo` for the history).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use browser_flags::model::{Action, Change, Event, Shard, Status};
use browser_flags::pipeline::{self, UpdateError, UpdateOptions};
use browser_flags::{parse, store, validate};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

struct Repo {
    dir: PathBuf,
}

impl Repo {
    fn git(&self, args: &[&str], date: &str) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn write(&self, path: &str, content: &str) {
        let full = self.dir.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, content).unwrap();
    }

    /// Commits everything in the work tree and returns the sha.
    fn commit(&self, message: &str, date: &str) -> String {
        self.git(&["add", "-A"], date);
        self.git(&["commit", "-q", "-m", message], date);
        self.git(&["rev-parse", "HEAD"], date)
    }
}

const OLD_ALL_JS: &str = "modules/libpref/src/init/all.js";
const ALL_JS: &str = "modules/libpref/init/all.js";
const STATIC_YAML: &str = "modules/libpref/init/StaticPrefList.yaml";
const FIREFOX_JS: &str = "browser/app/profile/firefox.js";
const LOOKANDFEEL: &str = "widget/nsXPLookAndFeel.cpp";
const VERSION: &str = "browser/config/version.txt";

struct History {
    repo: Repo,
    /// Commit shas by name.
    sha: BTreeMap<&'static str, String>,
}

fn build_repo(dir: &Path) -> History {
    fs::create_dir_all(dir).unwrap();
    let repo = Repo {
        dir: dir.to_path_buf(),
    };
    repo.git(&["init", "-q", "-b", "main"], "2023-09-11T09:00:00Z");
    let mut sha = BTreeMap::new();

    repo.write(VERSION, "120.0a1\n");
    repo.write(
        OLD_ALL_JS,
        "pref(\"a.b\", true);\npref(\"a.c\", 1);\npref(\"a.d\", \"x\");\n",
    );
    sha.insert(
        "add",
        repo.commit("Bug 100 - Add prefs. r=a", "2023-09-11T10:00:00Z"),
    );

    repo.write(
        OLD_ALL_JS,
        "pref(\"a.b\", true);\npref(\"a.c\", 2);\npref(\"a.d\", \"x\");\n",
    );
    sha.insert(
        "change",
        repo.commit("Bug 101 - Raise a.c. r=a", "2023-09-18T10:00:00Z"),
    );

    repo.write(
        OLD_ALL_JS,
        "pref(\"a.b\", true);\npref(\"a.c\", 2);\npref(\"a.d\", \"x\");\n#ifdef XP_WIN\npref(\"a.w\", true);\n#else\npref(\"a.w\", false);\n#endif\n",
    );
    sha.insert(
        "variant",
        repo.commit("Bug 102 - Add a.w. r=a", "2023-09-19T10:00:00Z"),
    );

    fs::create_dir_all(repo.dir.join("modules/libpref/init")).unwrap();
    repo.git(&["mv", OLD_ALL_JS, ALL_JS], "2023-09-20T10:00:00Z");
    repo.write(VERSION, "121.0a1\n");
    sha.insert(
        "rename",
        repo.commit("Bug 103 - Move all.js. r=a", "2023-09-20T10:00:00Z"),
    );

    repo.write(
        ALL_JS,
        "pref(\"a.c\", 2);\npref(\"a.d\", \"x\");\n#ifdef XP_WIN\npref(\"a.w\", true);\n#else\npref(\"a.w\", false);\n#endif\n",
    );
    repo.write(
        STATIC_YAML,
        "- name: a.b\n  type: RelaxedAtomicBool\n  value: true\n  mirror: always\n",
    );
    sha.insert(
        "move",
        repo.commit(
            "Bug 104 - Move a.b to StaticPrefList. r=a",
            "2023-09-25T10:00:00Z",
        ),
    );

    repo.write(
        ALL_JS,
        "pref(\"a.c\", 1);\npref(\"a.d\", \"x\");\n#ifdef XP_WIN\npref(\"a.w\", true);\n#else\npref(\"a.w\", false);\n#endif\n",
    );
    let change = sha["change"].clone();
    sha.insert(
        "revert",
        repo.commit(
            &format!(
                "Revert \"Bug 101 - Raise a.c. r=a\" for failures\n\nThis reverts commit {change}.\n\nDifferential Revision: https://phabricator.services.mozilla.com/D123\n"
            ),
            "2023-09-26T10:00:00Z",
        ),
    );

    repo.git(&["switch", "-q", "-c", "side"], "2023-09-27T07:00:00Z");
    repo.write(
        ALL_JS,
        "pref(\"a.c\", 1);\npref(\"a.d\", \"x\");\n#ifdef XP_WIN\npref(\"a.w\", true);\n#else\npref(\"a.w\", false);\n#endif\npref(\"a.s\", true);\n",
    );
    sha.insert(
        "side",
        repo.commit("Bug 105 - Side pref. r=a", "2023-09-27T08:00:00Z"),
    );
    repo.git(&["switch", "-q", "main"], "2023-09-28T07:00:00Z");
    repo.write(FIREFOX_JS, "pref(\"f.x\", true);\n");
    sha.insert(
        "firefox",
        repo.commit("Bug 106 - Add f.x. r=a", "2023-09-28T08:00:00Z"),
    );
    repo.write(FIREFOX_JS, "");
    repo.write(
        LOOKANDFEEL,
        "static const char sIntPrefs[][42] = {\n    \"f.x\", \"ui.y\"};\n",
    );
    sha.insert(
        "lookandfeel",
        repo.commit(
            "Bug 107 - Read f.x in LookAndFeel. r=a",
            "2023-09-28T09:00:00Z",
        ),
    );
    repo.git(
        &["merge", "-q", "--no-ff", "-m", "Merge side", "side"],
        "2023-09-29T10:00:00Z",
    );
    sha.insert(
        "merge",
        repo.git(&["rev-parse", "HEAD"], "2023-09-29T10:00:00Z"),
    );
    History { repo, sha }
}

fn options(repo: &Path, data: &Path, git_ref: &str, full: bool) -> UpdateOptions {
    UpdateOptions {
        browser: "firefox".into(),
        repo: repo.to_path_buf(),
        graph_repo: None,
        data: data.to_path_buf(),
        git_ref: git_ref.into(),
        full,
        jobs: Some(2),
    }
}

fn update(repo: &Path, data: &Path, git_ref: &str, full: bool) -> pipeline::UpdateSummary {
    pipeline::update_with(&options(repo, data, git_ref, full), parse::parse).unwrap()
}

fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                out.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn mtimes(root: &Path) -> BTreeMap<String, std::time::SystemTime> {
    snapshot(root)
        .keys()
        .map(|k| {
            (
                k.clone(),
                fs::metadata(root.join(k)).unwrap().modified().unwrap(),
            )
        })
        .collect()
}

fn all_events(data: &Path) -> Vec<Event> {
    store::read_shards(data, "firefox")
        .unwrap()
        .into_iter()
        .flat_map(|s| s.events)
        .collect()
}

struct Expected {
    commit: &'static str,
    flag: &'static str,
    source: &'static str,
    action: Action,
    from: Option<&'static str>,
    changes: Option<Vec<Change>>,
}

fn x(
    commit: &'static str,
    flag: &'static str,
    source: &'static str,
    action: Action,
    from: Option<&'static str>,
    changes: Option<Vec<Change>>,
) -> Expected {
    Expected {
        commit,
        flag,
        source,
        action,
        from,
        changes,
    }
}

#[test]
fn full_history_produces_the_expected_events() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    use Action::*;
    let expected = vec![
        x("add", "a.b", "all-js", Added, None, None),
        x("add", "a.c", "all-js", Added, None, None),
        x("add", "a.d", "all-js", Added, None, None),
        x(
            "change",
            "a.c",
            "all-js",
            Changed,
            None,
            Some(vec![Change::Value]),
        ),
        x("variant", "a.w", "all-js", Added, None, None),
        // "rename" produces nothing.
        x(
            "move",
            "a.b",
            "static-prefs",
            Moved,
            Some("all-js"),
            Some(vec![]),
        ),
        x(
            "revert",
            "a.c",
            "all-js",
            Changed,
            None,
            Some(vec![Change::Value]),
        ),
        x("side", "a.s", "all-js", Added, None, None),
        x("firefox", "f.x", "firefox-js", Added, None, None),
        // Moves are never paired into or out of lookandfeel.
        x("lookandfeel", "f.x", "firefox-js", Removed, None, None),
        x("lookandfeel", "f.x", "lookandfeel", Added, None, None),
        x("lookandfeel", "ui.y", "lookandfeel", Added, None, None),
        // "merge" produces nothing.
    ];
    let got = all_events(&data);
    let shown = |e: &Event| {
        let name = h
            .sha
            .iter()
            .find(|(_, v)| **v == e.commit)
            .map_or("?", |(k, _)| *k);
        (
            name.to_string(),
            e.flag.clone(),
            e.source.clone(),
            e.action,
            e.from.clone(),
            e.changes.clone(),
        )
    };
    let want: Vec<_> = expected
        .iter()
        .map(|e| {
            (
                e.commit.to_string(),
                e.flag.to_string(),
                e.source.to_string(),
                e.action,
                e.from.map(String::from),
                e.changes.clone(),
            )
        })
        .collect();
    assert_eq!(got.iter().map(shown).collect::<Vec<_>>(), want);

    let value = |v: &Option<Vec<browser_flags::model::Variant>>| {
        serde_json::to_value(v.as_ref().unwrap()).unwrap()
    };
    let change = got.iter().find(|e| e.commit == h.sha["change"]).unwrap();
    assert_eq!(
        value(&change.before),
        json!([{"value": "1", "type": "int", "kind": "pref"}])
    );
    assert_eq!(
        value(&change.after),
        json!([{"value": "2", "type": "int", "kind": "pref"}])
    );
    let variant = got.iter().find(|e| e.flag == "a.w").unwrap();
    assert_eq!(
        value(&variant.after),
        json!([
            {"when": "!defined(XP_WIN)", "value": "false", "type": "bool", "kind": "pref"},
            {"when": "defined(XP_WIN)", "value": "true", "type": "bool", "kind": "pref"}
        ])
    );
    let moved = got.iter().find(|e| e.action == Moved).unwrap();
    assert_eq!(
        value(&moved.before),
        json!([{"value": "true", "type": "bool", "kind": "pref"}])
    );
    assert_eq!(
        value(&moved.after),
        json!([{"value": "true", "type": "RelaxedAtomicBool", "mirror": "always"}])
    );
}

#[test]
fn commit_records_carry_metadata_and_skip_silent_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    let shards: Vec<Shard> = store::read_shards(&data, "firefox").unwrap();
    assert_eq!(
        shards.iter().map(|s| s.week.as_str()).collect::<Vec<_>>(),
        ["2023-W37", "2023-W38", "2023-W39"]
    );
    let commits: BTreeMap<&str, &browser_flags::model::CommitRecord> = shards
        .iter()
        .flat_map(|s| s.commits.iter())
        .map(|c| (c.sha.as_str(), c))
        .collect();
    for silent in ["rename", "merge"] {
        assert!(!commits.contains_key(h.sha[silent].as_str()), "{silent}");
    }
    assert!(commits.contains_key(h.sha["side"].as_str()));

    let add = commits[h.sha["add"].as_str()];
    assert_eq!(add.date, "2023-09-11T10:00:00Z");
    assert_eq!(add.subject, "Bug 100 - Add prefs. r=a");
    assert_eq!(add.bugs, vec![100]);
    assert_eq!(add.version.as_deref(), Some("120.0a1"));
    assert_eq!(add.events, 3);
    assert!(!add.backout);

    let revert = commits[h.sha["revert"].as_str()];
    assert!(revert.backout);
    assert_eq!(revert.bugs, vec![101]);
    assert_eq!(revert.reverts, vec![h.sha["change"].clone()]);
    assert_eq!(revert.revision.as_deref(), Some("D123"));
    assert_eq!(revert.version.as_deref(), Some("121.0a1"));
}

#[test]
fn flags_and_meta_describe_the_ref() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    let meta = store::read_meta(&data, "firefox").unwrap().unwrap();
    assert_eq!(meta.last_commit, h.sha["merge"]);
    assert_eq!(meta.last_commit_date, "2023-09-29T10:00:00Z");
    assert_eq!(meta.version, "121.0a1");

    let flags = store::read_flags(&data, "firefox").unwrap().unwrap();
    assert_eq!(flags.commit, h.sha["merge"]);
    let names: Vec<_> = flags.flags.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["a.b", "a.c", "a.d", "a.s", "a.w", "f.x", "ui.y"]);
    assert!(flags.flags.iter().all(|f| f.status == Status::Active));
    let a_b = &flags.flags[0];
    assert_eq!(a_b.sources, vec!["static-prefs"]);
    assert_eq!(a_b.events, 2);
    assert_eq!(a_b.first.as_ref().unwrap().commit, h.sha["add"]);
    assert_eq!(a_b.last.as_ref().unwrap().commit, h.sha["move"]);
}

#[test]
fn incremental_equals_full_and_second_run_is_a_no_op() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let full = tmp.path().join("full");
    let inc = tmp.path().join("inc");
    update(&h.repo.dir, &full, "main", true);

    update(&h.repo.dir, &inc, &h.sha["move"], false);
    assert_ne!(snapshot(&inc), snapshot(&full));
    update(&h.repo.dir, &inc, "main", false);
    assert_eq!(snapshot(&inc), snapshot(&full));

    let before = mtimes(&inc);
    std::thread::sleep(Duration::from_millis(50));
    let summary = update(&h.repo.dir, &inc, "main", false);
    assert_eq!(summary, pipeline::UpdateSummary::default());
    assert_eq!(mtimes(&inc), before);
    assert_eq!(snapshot(&inc), snapshot(&full));

    // Re-running --full over existing data changes nothing either.
    let before = mtimes(&full);
    std::thread::sleep(Duration::from_millis(50));
    update(&h.repo.dir, &full, "main", true);
    assert_eq!(mtimes(&full), before);
    assert_eq!(snapshot(&inc), snapshot(&full));
}

#[test]
fn up_to_date_run_rebuilds_derived_files() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);
    let good = snapshot(&data);

    // As if written by an older extractor that lacked a field.
    let flags = data.join("firefox/flags.json");
    fs::write(&flags, "{}\n").unwrap();
    let summary = update(&h.repo.dir, &data, "main", false);
    assert_eq!(summary, pipeline::UpdateSummary::default());
    assert_eq!(snapshot(&data), good);
}

#[test]
fn full_deletes_stale_shards() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);
    let good = snapshot(&data);

    let stale = store::shard_path(&data, "firefox", "1999-W01");
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, "{}\n").unwrap();
    update(&h.repo.dir, &data, "main", true);
    assert!(!stale.exists());
    assert!(!stale.parent().unwrap().exists());
    assert_eq!(snapshot(&data), good);
}

#[test]
fn ref_advance_without_pref_changes_only_updates_state_files() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);
    let before = snapshot(&data);

    h.repo.write("README", "unrelated\n");
    let head = h.repo.commit("Bug 200 - Unrelated", "2023-10-02T10:00:00Z");
    let summary = update(&h.repo.dir, &data, "main", false);
    assert_eq!(
        (summary.commits, summary.events, summary.shards_written),
        (0, 0, 0)
    );

    let after = snapshot(&data);
    let changed: Vec<_> = after
        .iter()
        .filter(|(k, v)| before.get(*k) != Some(v))
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(changed, ["firefox/flags.json", "firefox/meta.json"]);
    let meta = store::read_meta(&data, "firefox").unwrap().unwrap();
    assert_eq!(meta.last_commit, head);

    let full = tmp.path().join("full");
    update(&h.repo.dir, &full, "main", true);
    assert_eq!(snapshot(&data), snapshot(&full));
}

#[test]
fn no_author_data_in_output_and_validate_passes() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    for (path, bytes) in snapshot(&data) {
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.contains("example.invalid"), "{path}");
        assert!(!text.contains("Test <"), "{path}");
    }

    let report = validate::validate(&data, Some(&h.repo.dir), parse::parse).unwrap();
    assert_eq!(report.violations, Vec::<String>::new());
    assert_eq!(report.replay_mismatches, Some(0));
    assert_eq!(report.files_checked, 3 + 3);
}

#[test]
fn validate_reports_violations() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    let path = store::shard_path(&data, "firefox", "2023-W38");
    let text = fs::read_to_string(&path).unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["commits"][0]["events"] = json!(7);
    v["commits"][0]["subject"] = json!("mail someone@example.com");
    fs::write(&path, serde_json::to_string(&v).unwrap()).unwrap();

    let report = validate::validate(&data, None, parse::parse).unwrap();
    let joined = report.violations.join("\n");
    assert!(joined.contains("says 7 events"), "{joined}");
    assert!(joined.contains("email address"), "{joined}");
}

fn state_error(err: &anyhow::Error) -> &UpdateError {
    err.downcast_ref::<UpdateError>().expect("UpdateError")
}

fn set_last_commit(data: &Path, sha: &str) {
    let path = data.join("firefox/meta.json");
    let text = fs::read_to_string(&path).unwrap();
    let mut meta: Value = serde_json::from_str(&text).unwrap();
    meta["last_commit"] = json!(sha);
    fs::write(&path, serde_json::to_string_pretty(&meta).unwrap()).unwrap();
}

#[test]
fn unknown_or_non_ancestor_state_commit_exits_3() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    set_last_commit(&data, &"0".repeat(40));
    let err = pipeline::update_with(&options(&h.repo.dir, &data, "main", false), parse::parse)
        .unwrap_err();
    assert_eq!(state_error(&err).exit_code(), 3);

    // A descendant of the ref is not an ancestor of it.
    set_last_commit(&data, &h.sha["merge"]);
    let err = pipeline::update_with(
        &options(&h.repo.dir, &data, &h.sha["revert"], false),
        parse::parse,
    )
    .unwrap_err();
    assert_eq!(state_error(&err).exit_code(), 3);

    // The binary maps it to process exit code 3.
    set_last_commit(&data, &"0".repeat(40));
    let status = Command::new(env!("CARGO_BIN_EXE_browser-flags"))
        .args(["update", "--repo"])
        .arg(&h.repo.dir)
        .arg("--data")
        .arg(&data)
        .args(["--ref", "main"])
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(3));
}

#[test]
fn shallow_boundary_exits_4() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let clone = tmp.path().join("clone");
    h.repo.git(
        &[
            "clone",
            "-q",
            "--depth",
            "2",
            &format!("file://{}", h.repo.dir.display()),
            clone.to_str().unwrap(),
        ],
        "2023-10-01T00:00:00Z",
    );
    let data = tmp.path().join("data");
    let err =
        pipeline::update_with(&options(&clone, &data, "HEAD", true), parse::parse).unwrap_err();
    assert_eq!(state_error(&err).exit_code(), 4);
}

#[test]
fn show_commit_prints_events_and_rejects_merges() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));

    let (record, events) =
        pipeline::show_commit(&h.repo.dir, "firefox", &h.sha["move"], parse::parse).unwrap();
    assert_eq!(record.sha, h.sha["move"]);
    assert_eq!(record.events, 1);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].action, Action::Moved);
    assert_eq!(events[0].from.as_deref(), Some("all-js"));

    let (_, none) =
        pipeline::show_commit(&h.repo.dir, "firefox", &h.sha["rename"], parse::parse).unwrap();
    assert!(none.is_empty());

    let err =
        pipeline::show_commit(&h.repo.dir, "firefox", &h.sha["merge"], parse::parse).unwrap_err();
    assert!(err.to_string().contains("merge"), "{err}");
}
