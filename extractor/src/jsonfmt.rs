//! Writer format: valid JSON with one minified record per line in record arrays.

use std::fmt::Write;

use anyhow::Result;
use serde::Serialize;

use crate::model::{FlagsFile, Meta, MilestonesFile, Shard, Sources};

fn string(s: &str) -> Result<String> {
    Ok(serde_json::to_string(s)?)
}

/// `[\n    <record>,\n    <record>\n  ]`, or `[]` when empty.
fn records<T: Serialize>(items: &[T]) -> Result<String> {
    if items.is_empty() {
        return Ok("[]".to_string());
    }
    let mut out = String::from("[\n");
    for (i, item) in items.iter().enumerate() {
        out.push_str("    ");
        out.push_str(&serde_json::to_string(item)?);
        out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
    }
    out.push_str("  ]");
    Ok(out)
}

pub fn shard_to_string(shard: &Shard) -> Result<String> {
    let mut out = String::new();
    writeln!(out, "{{")?;
    writeln!(out, "  \"schema\": {},", shard.schema)?;
    writeln!(out, "  \"browser\": {},", string(&shard.browser)?)?;
    writeln!(out, "  \"week\": {},", string(&shard.week)?)?;
    writeln!(out, "  \"commits\": {},", records(&shard.commits)?)?;
    writeln!(out, "  \"events\": {}", records(&shard.events)?)?;
    writeln!(out, "}}")?;
    Ok(out)
}

pub fn flags_to_string(flags: &FlagsFile) -> Result<String> {
    let mut out = String::new();
    writeln!(out, "{{")?;
    writeln!(out, "  \"schema\": {},", flags.schema)?;
    writeln!(out, "  \"browser\": {},", string(&flags.browser)?)?;
    writeln!(out, "  \"commit\": {},", string(&flags.commit)?)?;
    writeln!(out, "  \"flags\": {}", records(&flags.flags)?)?;
    writeln!(out, "}}")?;
    Ok(out)
}

pub fn sources_to_string(sources: &Sources) -> Result<String> {
    let mut out = String::new();
    writeln!(out, "{{")?;
    writeln!(out, "  \"schema\": {},", sources.schema)?;
    writeln!(out, "  \"sources\": {}", records(&sources.sources)?)?;
    writeln!(out, "}}")?;
    Ok(out)
}

/// Plain 2-space pretty JSON plus trailing newline.
pub fn meta_to_string(meta: &Meta) -> Result<String> {
    let mut out = serde_json::to_string_pretty(meta)?;
    out.push('\n');
    Ok(out)
}

pub fn milestones_to_string(file: &MilestonesFile) -> Result<String> {
    let mut out = String::new();
    writeln!(out, "{{")?;
    writeln!(out, "  \"schema\": {},", file.schema)?;
    writeln!(out, "  \"browser\": {},", string(&file.browser)?)?;
    writeln!(out, "  \"milestones\": {}", records(&file.milestones)?)?;
    writeln!(out, "}}")?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;

    struct Case {
        name: &'static str,
        file: &'static str,
    }

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/data/firefox")
    }

    fn read(rel: &str) -> String {
        fs::read_to_string(fixtures().join(rel)).unwrap()
    }

    #[test]
    fn fixtures_round_trip_byte_for_byte() {
        let cases = [
            Case {
                name: "shard W37",
                file: "events/2023/2023-W37.json",
            },
            Case {
                name: "shard W38",
                file: "events/2023/2023-W38.json",
            },
            Case {
                name: "shard W39",
                file: "events/2023/2023-W39.json",
            },
            Case {
                name: "flags",
                file: "flags.json",
            },
            Case {
                name: "sources",
                file: "sources.json",
            },
            Case {
                name: "meta",
                file: "meta.json",
            },
        ];
        for case in cases {
            let text = read(case.file);
            let written = if case.file.starts_with("events/") {
                shard_to_string(&serde_json::from_str(&text).unwrap()).unwrap()
            } else if case.file == "flags.json" {
                flags_to_string(&serde_json::from_str(&text).unwrap()).unwrap()
            } else if case.file == "sources.json" {
                sources_to_string(&serde_json::from_str(&text).unwrap()).unwrap()
            } else {
                meta_to_string(&serde_json::from_str(&text).unwrap()).unwrap()
            };
            assert_eq!(written, text, "{}", case.name);
        }
    }

    #[test]
    fn chromium_fixtures_round_trip_byte_for_byte() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/data/chromium");
        let mut files = vec!["flags.json", "sources.json", "meta.json", "milestones.json"]
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        for year in fs::read_dir(dir.join("events")).unwrap() {
            for shard in fs::read_dir(year.unwrap().path()).unwrap() {
                let path = shard.unwrap().path();
                files.push(path.strip_prefix(&dir).unwrap().to_path_buf());
            }
        }
        assert!(files.len() >= 6, "{files:?}");
        for file in files {
            let text = fs::read_to_string(dir.join(&file)).unwrap();
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let written = if file.starts_with("events") {
                shard_to_string(&serde_json::from_str(&text).unwrap()).unwrap()
            } else {
                match name.as_str() {
                    "flags.json" => flags_to_string(&serde_json::from_str(&text).unwrap()),
                    "sources.json" => sources_to_string(&serde_json::from_str(&text).unwrap()),
                    "milestones.json" => {
                        milestones_to_string(&serde_json::from_str(&text).unwrap())
                    }
                    _ => meta_to_string(&serde_json::from_str(&text).unwrap()),
                }
                .unwrap()
            };
            assert_eq!(written, text, "{}", file.display());
        }
    }

    #[test]
    fn empty_arrays_are_written_inline() {
        let shard = Shard {
            schema: 1,
            browser: "firefox".into(),
            week: "2023-W38".into(),
            commits: vec![],
            events: vec![],
        };
        let text = shard_to_string(&shard).unwrap();
        assert!(text.contains("\"commits\": [],\n  \"events\": []\n"));
        assert_eq!(serde_json::from_str::<Shard>(&text).unwrap(), shard);
    }
}
