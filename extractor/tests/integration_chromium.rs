//! End to end on synthetic Chromium-like repositories: Blink runtime features and chrome://flags.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use browser_flags::git::Git;
use browser_flags::model::{Action, Change, Event};
use browser_flags::pipeline::{self, UpdateOptions};
use browser_flags::{milestones, parse, store, validate};
use pretty_assertions::assert_eq;

const IN_PAGE: &str = "third_party/WebKit/Source/core/page/RuntimeEnabledFeatures.in";
const IN_PLATFORM: &str = "third_party/WebKit/Source/platform/RuntimeEnabledFeatures.in";
const JSON5_WEBKIT: &str = "third_party/WebKit/Source/platform/RuntimeEnabledFeatures.json5";
const JSON5_BLINK: &str = "third_party/blink/renderer/platform/runtime_enabled_features.json5";

struct Repo {
    dir: PathBuf,
}

impl Repo {
    fn git(&self, args: &[&str], date: &str) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(["-c", "commit.gpgsign=false"])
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

    fn remove(&self, path: &str) {
        fs::remove_file(self.dir.join(path)).unwrap();
    }

    fn commit(&self, message: &str, date: &str) -> String {
        self.git(&["add", "-A"], date);
        self.git(&["commit", "-q", "-m", message], date);
        self.git(&["rev-parse", "HEAD"], date)
    }
}

const IN_V1: &str = "// Runtime features.\nFeatureA status=experimental\nFeatureB status=test\n";
const IN_V2: &str = "// Runtime features.\nFeatureA status=stable\nFeatureB status=test\n";
const JSON5_V1: &str = r#"{
  // Runtime features.
  parameters: {
    status: {
      valid_values: ["stable", "experimental", "test"],
    },
  },
  data: [
    {
      name: "FeatureA",
      status: "stable",
    },
    {
      name: "FeatureB",
      status: "test",
    },
  ],
}
"#;

fn json5_with_c(trial: &str, with_b: bool) -> String {
    let b = if with_b {
        "    {\n      name: \"FeatureB\",\n      status: \"test\",\n    },\n"
    } else {
        ""
    };
    format!(
        "{{\n  data: [\n    {{\n      name: \"FeatureA\",\n      status: \"stable\",\n    }},\n{b}    {{\n      name: \"FeatureC\",\n      origin_trial_feature_name: \"{trial}\",\n      status: {{\"Android\": \"test\", \"default\": \"experimental\"}},\n    }},\n  ],\n}}\n"
    )
}

struct History {
    repo: Repo,
    c: BTreeMap<&'static str, String>,
}

fn build_repo(dir: &Path) -> History {
    fs::create_dir_all(dir).unwrap();
    let repo = Repo {
        dir: dir.to_path_buf(),
    };
    repo.git(&["init", "-q", "-b", "main"], "2013-04-29T10:00:00Z");
    let mut c = BTreeMap::new();

    repo.write(IN_PAGE, IN_V1);
    repo.write("README", "x\n");
    c.insert(
        "add",
        repo.commit(
            "Add runtime features\n\nBUG=12345\n\ngit-svn-id: svn://svn.chromium.org/chrome/trunk/src@200000 0039d316-1c4b-4281-b951-d872f2087c98",
            "2013-04-29T10:00:00Z",
        ),
    );

    repo.remove(IN_PAGE);
    repo.write(IN_PLATFORM, IN_V1);
    c.insert(
        "move_in",
        repo.commit(
            "Move RuntimeEnabledFeatures.in to platform",
            "2013-10-25T10:00:00Z",
        ),
    );

    repo.write(IN_PLATFORM, IN_V2);
    c.insert(
        "ship_a",
        repo.commit(
            "Ship FeatureA\n\nBug: 777\nChange-Id: I0123456789abcdef0123456789abcdef01234567\nReviewed-on: https://chromium-review.googlesource.com/c/chromium/src/+/5000\nReviewed-by: Someone <someone@example.invalid>\nCr-Commit-Position: refs/heads/master@{#400000}",
            "2016-06-01T10:00:00Z",
        ),
    );

    repo.remove(IN_PLATFORM);
    repo.write(JSON5_WEBKIT, JSON5_V1);
    c.insert(
        "to_json5",
        repo.commit(
            "Convert RuntimeEnabledFeatures.in config file to JSON5 format.",
            "2017-02-09T10:00:00Z",
        ),
    );

    repo.remove(JSON5_WEBKIT);
    repo.write(JSON5_BLINK, JSON5_V1);
    c.insert(
        "to_blink",
        repo.commit(
            "Move Source/platform to renderer/platform",
            "2018-04-07T10:00:00Z",
        ),
    );

    repo.write(JSON5_BLINK, &json5_with_c("TrialOne", true));
    c.insert(
        "add_c",
        repo.commit(
            "Add FeatureC\n\nBug: 888, chromium:889, b:123\nReviewed-on: https://chromium-review.googlesource.com/c/chromium/src/+/6000\nCr-Commit-Position: refs/heads/main@{#900000}",
            "2021-06-03T10:00:00Z",
        ),
    );

    repo.write(JSON5_BLINK, &json5_with_c("TrialTwo", true));
    c.insert(
        "trial",
        repo.commit(
            "Rename the FeatureC trial\n\nCr-Commit-Position: refs/heads/main@{#900100}",
            "2021-06-10T10:00:00Z",
        ),
    );

    repo.write(JSON5_BLINK, &json5_with_c("TrialTwo", false));
    let trial = c["trial"].clone();
    c.insert(
        "revert",
        repo.commit(
            &format!(
                "Revert \"Add FeatureB\"\n\nThis reverts commit {trial}.\n\nCr-Commit-Position: refs/heads/main@{{#900200}}"
            ),
            "2021-06-11T10:00:00Z",
        ),
    );
    History { repo, c }
}

fn options(repo: &Path, data: &Path, git_ref: &str, full: bool) -> UpdateOptions {
    UpdateOptions {
        browser: "chromium".into(),
        repo: repo.to_path_buf(),
        graph_repo: None,
        data: data.to_path_buf(),
        git_ref: git_ref.into(),
        full,
        jobs: Some(2),
    }
}

fn update(repo: &Path, data: &Path, git_ref: &str, full: bool) {
    pipeline::update_with(&options(repo, data, git_ref, full), parse::parse).unwrap();
}

fn all_events(data: &Path) -> Vec<Event> {
    store::read_shards(data, "chromium")
        .unwrap()
        .into_iter()
        .flat_map(|s| s.events)
        .collect()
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

#[test]
fn blink_history_produces_the_expected_events() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    // (commit, flag, action, changes); moves of the file and the format change emit nothing.
    let want = vec![
        (h.c["add"].clone(), "FeatureA", Action::Added, None),
        (h.c["add"].clone(), "FeatureB", Action::Added, None),
        (
            h.c["ship_a"].clone(),
            "FeatureA",
            Action::Changed,
            Some(vec![Change::Value]),
        ),
        (h.c["add_c"].clone(), "FeatureC", Action::Added, None),
        (
            h.c["trial"].clone(),
            "FeatureC",
            Action::Changed,
            Some(vec![Change::Meta]),
        ),
        (h.c["revert"].clone(), "FeatureB", Action::Removed, None),
    ];
    let mut want: Vec<_> = want
        .into_iter()
        .map(|(c, f, a, ch)| (c, f.to_string(), a, ch))
        .collect();
    let mut got: Vec<_> = all_events(&data)
        .into_iter()
        .map(|e| {
            assert_eq!(e.source, "blink-runtime");
            (e.commit, e.flag, e.action, e.changes)
        })
        .collect();
    want.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    got.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    assert_eq!(got, want);
}

#[test]
fn commit_records_carry_chromium_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    let commits: BTreeMap<String, _> = store::read_shards(&data, "chromium")
        .unwrap()
        .into_iter()
        .flat_map(|s| s.commits)
        .map(|c| (c.sha.clone(), c))
        .collect();
    let silent = ["move_in", "to_json5", "to_blink"];
    for key in silent {
        assert!(!commits.contains_key(&h.c[key]), "{key} has no events");
    }
    let add = &commits[&h.c["add"]];
    assert_eq!(
        (add.bugs.clone(), add.position),
        (vec![12345], Some(200000))
    );
    let ship = &commits[&h.c["ship_a"]];
    assert_eq!(ship.bugs, vec![777]);
    assert_eq!(ship.revision.as_deref(), Some("5000"));
    assert_eq!(ship.position, Some(400000));
    let add_c = &commits[&h.c["add_c"]];
    assert_eq!(add_c.bugs, vec![888, 889]);
    let revert = &commits[&h.c["revert"]];
    assert!(revert.backout);
    assert_eq!(revert.reverts, vec![h.c["trial"].clone()]);
    assert!(commits.values().all(|c| c.version.is_none()));
}

#[test]
fn incremental_equals_full() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    let full = tmp.path().join("full");
    let inc = tmp.path().join("inc");
    update(&h.repo.dir, &full, "main", true);
    update(&h.repo.dir, &inc, &h.c["to_json5"], true);
    update(&h.repo.dir, &inc, "main", false);
    assert_eq!(snapshot(&inc), snapshot(&full));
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
        assert!(!text.contains("Someone"), "{path}");
    }
    let report = validate::validate(&data, Some(&h.repo.dir), parse::parse).unwrap();
    assert_eq!(report.violations, Vec::<String>::new());
    assert_eq!(report.replay_mismatches, Some(0));
}

#[test]
fn milestones_label_flag_refs() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_repo(&tmp.path().join("repo"));
    // Branch points at positions 400000 (M10) and 900000 (M11); M12 is on trunk.
    h.repo.git(
        &["tag", "10.0.100.0", &h.c["ship_a"]],
        "2026-01-01T00:00:00Z",
    );
    h.repo.git(
        &["tag", "11.0.200.0", &h.c["add_c"]],
        "2026-01-01T00:00:00Z",
    );
    h.repo.git(
        &["tag", "12.0.300.0", &h.c["revert"]],
        "2026-01-01T00:00:00Z",
    );
    let releases = Repo {
        dir: tmp.path().join("releases"),
    };
    fs::create_dir_all(&releases.dir).unwrap();
    releases.git(&["init", "-q", "-b", "releases"], "2018-05-01T00:00:00Z");
    for (subject, date) in [
        (
            "release: Chromium 10.0.100 (10.0.100.5)",
            "2018-05-01T12:00:00Z",
        ),
        ("release: Chromium 11 (11.0.200.1)", "2021-07-01T12:00:00Z"),
    ] {
        releases.git(&["commit", "-q", "--allow-empty", "-m", subject], date);
    }

    let data = tmp.path().join("data");
    let table = milestones::compute(
        &Git::new(&h.repo.dir),
        "main",
        &Git::new(&releases.dir),
        "releases",
    )
    .unwrap();
    let got: Vec<_> = table
        .milestones
        .iter()
        .map(|m| (m.milestone, m.position, m.stable_date.as_deref()))
        .collect();
    assert_eq!(
        got,
        vec![
            (10, 400000, Some("2018-05-01")),
            (11, 900000, Some("2021-07-01")),
        ]
    );
    store::write_milestones(&data, &table).unwrap();
    update(&h.repo.dir, &data, "main", true);

    let flags = store::read_flags(&data, "chromium").unwrap().unwrap();
    let version =
        |r: &Option<browser_flags::model::Ref>| r.as_ref().and_then(|r| r.version.clone());
    let got: Vec<_> = flags
        .flags
        .iter()
        .map(|f| {
            (
                f.name.as_str(),
                version(&f.first),
                version(&f.last),
                version(&f.removed),
            )
        })
        .collect();
    let v = |s: &str| Some(s.to_string());
    assert_eq!(
        got,
        vec![
            ("FeatureA", v("10"), v("10"), None),
            ("FeatureB", v("10"), v("12"), v("12")),
            ("FeatureC", v("11"), v("12"), None),
        ]
    );
    let meta = store::read_meta(&data, "chromium").unwrap().unwrap();
    assert_eq!(meta.version, "12");
    let report = validate::validate(&data, Some(&h.repo.dir), parse::parse).unwrap();
    assert_eq!(report.violations, Vec::<String>::new());
}

const LABS: &str = "chrome/browser/labs.cc";
const ABOUT_FLAGS: &str = "chrome/browser/about_flags.cc";
const METADATA: &str = "chrome/browser/flag-metadata.json";
const NEVER_EXPIRE: &str = "chrome/browser/flag-never-expire-list.json";
const DESCRIPTIONS: &str = "chrome/browser/flag_descriptions.h";

const LABS_2010: &str = r#"
const Experiment kExperiments[] = {
  {
    "vertical-tabs",
    IDS_LABS_LEFTTABS_NAME,
    IDS_LABS_LEFTTABS_DESCRIPTION,
    kOsWin,
    switches::kEnableVerticalTabs
  }
};
"#;

const ABOUT_FLAGS_V1: &str = r#"
const FeatureEntry kFeatureEntries[] = {
    {"vertical-tabs", flag_descriptions::kVerticalTabsName,
     flag_descriptions::kVerticalTabsDescription, kOsWin,
     SINGLE_VALUE_TYPE(switches::kEnableVerticalTabs)},
};
"#;

// Reflowed, with a comment and a second flag under `#if`.
const ABOUT_FLAGS_V2: &str = r#"
const FeatureEntry kFeatureEntries[] = {
    // Tabs on the left.
    {"vertical-tabs",
     flag_descriptions::kVerticalTabsName,
     flag_descriptions::kVerticalTabsDescription,
     kOsWin,
     SINGLE_VALUE_TYPE(switches::kEnableVerticalTabs)},
#if BUILDFLAG(IS_ANDROID)
    {"zero-copy", flag_descriptions::kZeroCopyName,
     flag_descriptions::kZeroCopyDescription, kOsAndroid,
     FEATURE_VALUE_TYPE(features::kZeroCopy)},
#endif
};
"#;

fn metadata(expiry: i32) -> String {
    format!(
        "// Header.\n[\n  {{\n    \"name\": \"vertical-tabs\",\n    \"owners\": [ \"someone@example.invalid\", \"//chrome/OWNERS\" ],\n    \"expiry_milestone\": {expiry}\n  }},\n]\n"
    )
}

const DESCRIPTIONS_H: &str = r#"
inline constexpr char kVerticalTabsName[] = "Vertical tabs";
inline constexpr char
    kVerticalTabsDescription[] = "Shows the tab strip "
                                 "on the left.";
"#;

/// (commit key, date, change to the work tree).
type Step<'a> = (&'a str, &'a str, &'a dyn Fn(&Repo));

fn build_flags_repo(dir: &Path) -> History {
    fs::create_dir_all(dir).unwrap();
    let repo = Repo {
        dir: dir.to_path_buf(),
    };
    repo.git(&["init", "-q", "-b", "main"], "2010-08-27T10:00:00Z");
    let mut c = BTreeMap::new();
    let pos = |n: u32| {
        format!(
            "\n\ngit-svn-id: svn://svn.chromium.org/chrome/trunk/src@{n} 0039d316-1c4b-4281-b951-d872f2087c98"
        )
    };
    let steps: [Step; 7] = [
        ("labs", "2010-08-27T10:00:00Z", &|r| {
            r.write(LABS, LABS_2010)
        }),
        ("rename", "2010-08-30T10:00:00Z", &|r| {
            r.remove(LABS);
            r.write(ABOUT_FLAGS, LABS_2010);
        }),
        ("modern", "2017-03-29T10:00:00Z", &|r| {
            r.write(ABOUT_FLAGS, ABOUT_FLAGS_V1);
            r.write(DESCRIPTIONS, DESCRIPTIONS_H);
        }),
        ("metadata", "2018-11-14T10:00:00Z", &|r| {
            r.write(METADATA, &metadata(80))
        }),
        ("never_expire", "2019-03-11T10:00:00Z", &|r| {
            r.write(METADATA, &metadata(-1));
            r.write(
                NEVER_EXPIRE,
                "// Never expire.\n[\n  \"vertical-tabs\",\n]\n",
            );
        }),
        ("reflow_add", "2020-01-10T10:00:00Z", &|r| {
            r.write(ABOUT_FLAGS, ABOUT_FLAGS_V2)
        }),
        ("descriptions", "2021-01-10T10:00:00Z", &|r| {
            r.write(DESCRIPTIONS, &format!("{DESCRIPTIONS_H}// Edited.\n"));
        }),
    ];
    for (i, (key, date, change)) in steps.into_iter().enumerate() {
        change(&repo);
        let n = 60000 + i as u32;
        c.insert(key, repo.commit(&format!("Step {key}{}", pos(n)), date));
    }
    History { repo, c }
}

#[test]
fn chrome_flags_history_and_docs() {
    let tmp = tempfile::tempdir().unwrap();
    let h = build_flags_repo(&tmp.path().join("repo"));
    let data = tmp.path().join("data");
    update(&h.repo.dir, &data, "main", true);

    // The rename, the switch to the modern table, the reflow and description edits emit nothing.
    let got: Vec<_> = all_events(&data)
        .into_iter()
        .map(|e| {
            let key = h.c.iter().find(|(_, sha)| **sha == e.commit).unwrap().0;
            (*key, e.flag, e.source, e.action, e.changes)
        })
        .collect();
    let s = |x: &str| x.to_string();
    assert_eq!(
        got,
        vec![
            (
                "labs",
                s("vertical-tabs"),
                s("about-flags"),
                Action::Added,
                None
            ),
            (
                "metadata",
                s("vertical-tabs"),
                s("flag-metadata"),
                Action::Added,
                None
            ),
            (
                "never_expire",
                s("vertical-tabs"),
                s("flag-metadata"),
                Action::Changed,
                Some(vec![Change::Value])
            ),
            (
                "never_expire",
                s("vertical-tabs"),
                s("flag-never-expire"),
                Action::Added,
                None
            ),
            (
                "reflow_add",
                s("zero-copy"),
                s("about-flags"),
                Action::Added,
                None
            ),
        ]
    );

    let flags = store::read_flags(&data, "chromium").unwrap().unwrap();
    let tabs = flags
        .flags
        .iter()
        .find(|f| f.name == "vertical-tabs")
        .unwrap();
    assert_eq!(
        tabs.sources,
        vec!["about-flags", "flag-metadata", "flag-never-expire"]
    );
    let entry = &tabs.defs["about-flags"][0];
    assert_eq!(
        (entry.value.as_str(), entry.ty.as_str()),
        ("kOsWin", "SINGLE_VALUE_TYPE")
    );
    assert_eq!(tabs.defs["flag-metadata"][0].value, "-1");
    assert_eq!(
        tabs.doc.get("about-flags").map(String::as_str),
        Some("Vertical tabs\n\nShows the tab strip on the left.")
    );
    let zero = flags.flags.iter().find(|f| f.name == "zero-copy").unwrap();
    assert_eq!(
        zero.defs["about-flags"][0].when.as_deref(),
        Some("BUILDFLAG(IS_ANDROID)")
    );
    assert!(
        !zero.doc.contains_key("about-flags"),
        "unresolved symbols give no doc"
    );

    for (path, bytes) in snapshot(&data) {
        assert!(
            !String::from_utf8(bytes)
                .unwrap()
                .contains("example.invalid"),
            "{path}"
        );
    }
    let report = validate::validate(&data, Some(&h.repo.dir), parse::parse).unwrap();
    assert_eq!(report.violations, Vec::<String>::new());
    assert_eq!(report.replay_mismatches, Some(0));
}
