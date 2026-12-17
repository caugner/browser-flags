//! Validates the hand-written fixture dataset against `schema/` and the `model` types.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use browser_flags::browsers;
use browser_flags::model::{FlagsFile, Meta, Shard, Sources, Status};
use jsonschema::Validator;
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn fixtures() -> PathBuf {
    root().join("fixtures/data/firefox")
}

fn read_json(path: &Path) -> Value {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn validator(name: &str) -> Validator {
    let schema = read_json(&root().join(format!("schema/{name}.schema.json")));
    jsonschema::validator_for(&schema).unwrap_or_else(|e| panic!("{name} schema: {e}"))
}

fn shard_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for year in fs::read_dir(fixtures().join("events")).unwrap() {
        for file in fs::read_dir(year.unwrap().path()).unwrap() {
            files.push(file.unwrap().path());
        }
    }
    files.sort();
    assert_eq!(files.len(), 3, "expected three weekly shards");
    files
}

fn errors(validator: &Validator, instance: &Value) -> Vec<String> {
    validator
        .iter_errors(instance)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect()
}

/// Typed round trip plus: every re-serialized record must appear verbatim as a line of
/// the file, which pins field order and omitted defaults to the writer format.
fn roundtrip<T: Serialize + DeserializeOwned>(path: &Path, records: impl Fn(&T) -> Vec<String>) {
    let text = fs::read_to_string(path).unwrap();
    let original: Value = serde_json::from_str(&text).unwrap();
    let typed: T =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(
        serde_json::to_value(&typed).unwrap(),
        original,
        "{}",
        path.display()
    );

    let lines: HashSet<&str> = text
        .lines()
        .map(|l| l.trim().trim_end_matches(','))
        .collect();
    for record in records(&typed) {
        assert!(
            lines.contains(record.as_str()),
            "{}: record not found verbatim as a line: {record}",
            path.display()
        );
    }
}

fn to_s<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap()
}

#[test]
fn fixtures_validate_against_schemas() {
    struct Case {
        name: String,
        schema: &'static str,
        file: PathBuf,
    }
    let mut cases = vec![
        Case {
            name: "meta".into(),
            schema: "meta",
            file: fixtures().join("meta.json"),
        },
        Case {
            name: "sources".into(),
            schema: "sources",
            file: fixtures().join("sources.json"),
        },
        Case {
            name: "flags".into(),
            schema: "flags",
            file: fixtures().join("flags.json"),
        },
    ];
    for file in shard_files() {
        cases.push(Case {
            name: format!("shard {}", file.file_name().unwrap().to_string_lossy()),
            schema: "events",
            file,
        });
    }
    for case in cases {
        let errs = errors(&validator(case.schema), &read_json(&case.file));
        assert!(errs.is_empty(), "{}: {errs:#?}", case.name);
    }
}

#[test]
fn fixtures_roundtrip_through_model() {
    roundtrip::<Meta>(&fixtures().join("meta.json"), |_| vec![]);
    roundtrip::<Sources>(&fixtures().join("sources.json"), |s| {
        s.sources.iter().map(to_s).collect()
    });
    roundtrip::<FlagsFile>(&fixtures().join("flags.json"), |f| {
        f.flags.iter().map(to_s).collect()
    });
    for file in shard_files() {
        roundtrip::<Shard>(&file, |s| {
            s.commits
                .iter()
                .map(to_s)
                .chain(s.events.iter().map(to_s))
                .collect()
        });
    }
}

#[test]
fn fixtures_are_internally_consistent() {
    let mut actions = HashSet::new();
    for file in shard_files() {
        let shard: Shard = serde_json::from_value(read_json(&file)).unwrap();
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        assert_eq!(shard.week, name);
        for commit in &shard.commits {
            let n = shard
                .events
                .iter()
                .filter(|e| e.commit == commit.sha)
                .count();
            assert_eq!(commit.events as usize, n, "{} {}", shard.week, commit.sha);
        }
        for event in &shard.events {
            assert!(
                shard.commits.iter().any(|c| c.sha == event.commit),
                "event without commit in {}",
                shard.week
            );
            actions.insert(to_s(&event.action));
        }
    }
    assert_eq!(
        actions.len(),
        4,
        "fixtures must cover every action: {actions:?}"
    );
}

#[test]
fn fixture_lines_match_defs_of_active_flags() {
    let flags: FlagsFile =
        serde_json::from_value(read_json(&fixtures().join("flags.json"))).unwrap();
    let mut seen = 0;
    for flag in &flags.flags {
        if flag.status == Status::Removed {
            assert!(flag.lines.is_empty(), "{}", flag.name);
        }
        for (source, lines) in &flag.lines {
            let defs = flag
                .defs
                .get(source)
                .unwrap_or_else(|| panic!("{}: lines for {source} without defs", flag.name));
            assert_eq!(lines.len(), defs.len(), "{} in {source}", flag.name);
            seen += 1;
        }
    }
    assert!(seen > 0, "fixtures must contain lines");
}

#[test]
fn flag_schema_validates_lines() {
    struct Case {
        name: &'static str,
        lines: Value,
        removed_flag: bool,
        valid: bool,
    }
    let cases = [
        Case {
            name: "one line per variant",
            lines: json!({"all-js": [12]}),
            removed_flag: false,
            valid: true,
        },
        Case {
            name: "lines on a removed flag",
            lines: json!({"all-js": [12]}),
            removed_flag: true,
            valid: false,
        },
        Case {
            name: "line zero",
            lines: json!({"all-js": [0]}),
            removed_flag: false,
            valid: false,
        },
        Case {
            name: "empty array",
            lines: json!({"all-js": []}),
            removed_flag: false,
            valid: false,
        },
        Case {
            name: "empty object",
            lines: json!({}),
            removed_flag: false,
            valid: false,
        },
        Case {
            name: "non-integer",
            lines: json!({"all-js": [1.5]}),
            removed_flag: false,
            valid: false,
        },
    ];
    let v = validator("flags");
    for case in cases {
        let (status, removed) = if case.removed_flag {
            (
                "removed",
                json!({"commit": "a".repeat(40), "date": "2023-09-20T10:11:12Z"}),
            )
        } else {
            ("active", Value::Null)
        };
        let flag = json!({
            "name": "a.b", "status": status, "sources": ["all-js"],
            "defs": {"all-js": [variant()]},
            "first": null, "last": null, "removed": removed, "events": 0,
            "lines": case.lines,
        });
        let doc =
            json!({"schema": 1, "browser": "firefox", "commit": "a".repeat(40), "flags": [flag]});
        let errs = errors(&v, &doc);
        assert_eq!(errs.is_empty(), case.valid, "{}: {errs:#?}", case.name);
    }
}

#[test]
fn registry_matches_fixture_sources_and_meta() {
    let spec = browsers::firefox::spec();
    let sources: Sources =
        serde_json::from_value(read_json(&fixtures().join("sources.json"))).unwrap();
    assert_eq!(spec.sources_file(), sources);

    let meta: Meta = serde_json::from_value(read_json(&fixtures().join("meta.json"))).unwrap();
    let rebuilt = spec.meta(&meta.last_commit, &meta.last_commit_date, &meta.version);
    assert_eq!(rebuilt, meta);
}

fn variant() -> Value {
    json!({"value": "true", "type": "bool"})
}

#[test]
fn event_schema_rejects_malformed_events() {
    struct Case {
        name: &'static str,
        event: Value,
        valid: bool,
    }
    let sha = "a".repeat(40);
    let base =
        |action: &str| json!({"commit": sha, "flag": "x.y", "source": "all-js", "action": action});
    let with = |action: &str, extra: Value| {
        let mut e = base(action);
        for (k, v) in extra.as_object().unwrap() {
            e[k] = v.clone();
        }
        e
    };
    let cases = [
        Case {
            name: "added with after",
            event: with("added", json!({"after": [variant()]})),
            valid: true,
        },
        Case {
            name: "added without after",
            event: base("added"),
            valid: false,
        },
        Case {
            name: "added with before",
            event: with(
                "added",
                json!({"after": [variant()], "before": [variant()]}),
            ),
            valid: false,
        },
        Case {
            name: "removed with before",
            event: with("removed", json!({"before": [variant()]})),
            valid: true,
        },
        Case {
            name: "removed with after",
            event: with(
                "removed",
                json!({"before": [variant()], "after": [variant()]}),
            ),
            valid: false,
        },
        Case {
            name: "changed complete",
            event: with(
                "changed",
                json!({"before": [variant()], "after": [variant()], "changes": ["value"]}),
            ),
            valid: true,
        },
        Case {
            name: "changed without changes",
            event: with(
                "changed",
                json!({"before": [variant()], "after": [variant()]}),
            ),
            valid: false,
        },
        Case {
            name: "changed with from",
            event: with(
                "changed",
                json!({"before": [variant()], "after": [variant()], "changes": [], "from": "a"}),
            ),
            valid: false,
        },
        Case {
            name: "pure move",
            event: with(
                "moved",
                json!({"from": "devtools-js", "before": [variant()], "after": [variant()], "changes": []}),
            ),
            valid: true,
        },
        Case {
            name: "moved without from",
            event: with(
                "moved",
                json!({"before": [variant()], "after": [variant()], "changes": []}),
            ),
            valid: false,
        },
        Case {
            name: "unknown change",
            event: with(
                "changed",
                json!({"before": [variant()], "after": [variant()], "changes": ["color"]}),
            ),
            valid: false,
        },
        Case {
            name: "locked false is not allowed",
            event: with(
                "added",
                json!({"after": [{"value": "1", "type": "int", "locked": false}]}),
            ),
            valid: false,
        },
    ];
    let v = validator("events");
    for case in cases {
        let doc = json!({
            "schema": 1, "browser": "firefox", "week": "2023-W38",
            "commits": [], "events": [case.event],
        });
        let errs = errors(&v, &doc);
        assert_eq!(errs.is_empty(), case.valid, "{}: {errs:#?}", case.name);
    }
}

#[test]
fn chromium_fixtures_validate_against_schemas() {
    let dir = root().join("fixtures/data/chromium");
    let mut cases = vec![
        ("meta", dir.join("meta.json")),
        ("sources", dir.join("sources.json")),
        ("flags", dir.join("flags.json")),
        ("milestones", dir.join("milestones.json")),
    ];
    for year in fs::read_dir(dir.join("events")).unwrap() {
        for file in fs::read_dir(year.unwrap().path()).unwrap() {
            cases.push(("events", file.unwrap().path()));
        }
    }
    assert!(cases.len() >= 6);
    for (schema, file) in cases {
        let errs = errors(&validator(schema), &read_json(&file));
        assert!(errs.is_empty(), "{}: {errs:#?}", file.display());
    }
}
