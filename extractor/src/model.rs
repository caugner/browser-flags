//! On-disk data model. Serialization must match `schema/*.schema.json` exactly,
//! including field order and omitted-when-default fields.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

fn is_false(b: &bool) -> bool {
    !*b
}

/// One definition of a flag in one source, optionally conditional on `when`.
/// Derived `Ord` (field order) defines the canonical variant order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    pub value: String,
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub sticky: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, String>,
}

/// Flag name to its sorted (and deduplicated) variants.
pub type ParsedFile = BTreeMap<String, Vec<Variant>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParseOutput {
    pub prefs: ParsedFile,
    /// Comment block above each pref (flag -> text). Kept apart from `prefs` so that editing a
    /// comment never produces events.
    pub docs: BTreeMap<String, String>,
    /// 1-based definition line of each variant (flag -> lines, index for index with `prefs`).
    /// Kept apart from `prefs` so that moving a pref never produces events.
    pub lines: BTreeMap<String, Vec<u32>>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Format {
    #[serde(rename = "prefs-js")]
    PrefsJs,
    #[serde(rename = "static-yaml")]
    StaticYaml,
    #[serde(rename = "static-h")]
    StaticH,
    #[serde(rename = "lookandfeel-cpp")]
    LookAndFeelCpp,
}

/// When a difference in `mirror` or `meta` counts as a `meta` change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetaRule {
    /// Only when both sides set `mirror`, so a move from a format without these fields
    /// (prefs-js) to one with them (static prefs) is not a change.
    MirrorGated,
    /// Always.
    Always,
}

impl Format {
    /// Removals and additions pair into moves only between sources of the same group; `None`
    /// never pairs (LookAndFeel entries override prefs defined elsewhere).
    pub fn move_group(self) -> Option<&'static str> {
        match self {
            Format::PrefsJs | Format::StaticYaml | Format::StaticH => Some("prefs"),
            Format::LookAndFeelCpp => None,
        }
    }

    pub fn meta_rule(self) -> MetaRule {
        match self {
            Format::PrefsJs | Format::StaticYaml | Format::StaticH | Format::LookAndFeelCpp => {
                MetaRule::MirrorGated
            }
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Format::PrefsJs => "prefs-js",
            Format::StaticYaml => "static-yaml",
            Format::StaticH => "static-h",
            Format::LookAndFeelCpp => "lookandfeel-cpp",
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Format {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "prefs-js" => Ok(Format::PrefsJs),
            "static-yaml" => Ok(Format::StaticYaml),
            "static-h" => Ok(Format::StaticH),
            "lookandfeel-cpp" => Ok(Format::LookAndFeelCpp),
            other => Err(format!(
                "unknown format `{other}` (expected prefs-js, static-yaml, static-h or lookandfeel-cpp)"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Core,
    Legacy,
    Extra,
}

/// A logical source: the effective blob is the one at the first existing path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    pub id: String,
    pub label: String,
    pub format: Format,
    pub tier: Tier,
    pub paths: Vec<String>,
}

impl SourceSpec {
    /// The `static-yaml` source also covers `.h` paths; the format follows the extension.
    pub fn format_for_path(&self, path: &str) -> Format {
        if self.format == Format::StaticYaml && path.ends_with(".h") {
            Format::StaticH
        } else {
            self.format
        }
    }
}

/// `sources.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    pub schema: u32,
    pub sources: Vec<SourceSpec>,
}

/// Declaration order is the canonical sort order for `changes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Condition,
    Value,
    Type,
    Attrs,
    Meta,
}

/// Declaration order is the canonical sort order for events of one flag and source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Added,
    Removed,
    Changed,
    Moved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub commit: String,
    pub flag: String,
    pub source: String,
    pub action: Action,
    /// Only for `moved`: the source the flag left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Absent for `added`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Vec<Variant>>,
    /// Absent for `removed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Vec<Variant>>,
    /// Present for `changed` and `moved` (may be empty for a pure move).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Vec<Change>>,
}

/// Compact commit record stored in a shard (not the git-level `git::CommitInfo`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitRecord {
    pub sha: String,
    pub date: String,
    pub subject: String,
    pub bugs: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub backout: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reverts: Vec<String>,
    /// Number of events of this commit (the UI collapses large commits).
    pub events: u32,
}

/// `events/<isoYear>/<isoYear>-W<ww>.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shard {
    pub schema: u32,
    pub browser: String,
    pub week: String,
    pub commits: Vec<CommitRecord>,
    pub events: Vec<Event>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ref {
    pub commit: String,
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlagRecord {
    pub name: String,
    pub status: Status,
    /// Keys of `defs`, in registry order.
    pub sources: Vec<String>,
    pub defs: BTreeMap<String, Vec<Variant>>,
    /// Serialized as `null` when absent.
    pub first: Option<Ref>,
    pub last: Option<Ref>,
    pub removed: Option<Ref>,
    pub events: u32,
    /// Source id -> comment above the pref at the ref. Only for active flags; omitted when empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub doc: BTreeMap<String, String>,
    /// Source id -> 1-based line of each variant's definition in `paths[0]` at the ref, index for
    /// index with `defs`. Only for active flags; omitted when empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lines: BTreeMap<String, Vec<u32>>,
}

/// `flags.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlagsFile {
    pub schema: u32,
    pub browser: String,
    pub commit: String,
    pub flags: Vec<FlagRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Urls {
    pub commit: String,
    pub bug: String,
    pub revision: String,
    pub file: String,
}

/// `meta.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meta {
    pub schema: u32,
    pub browser: String,
    pub label: String,
    pub repo: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub last_commit: String,
    pub last_commit_date: String,
    pub version: String,
    pub urls: Urls,
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Case {
        name: &'static str,
        variant: Variant,
        want: &'static str,
    }

    fn base() -> Variant {
        Variant {
            when: None,
            value: "true".into(),
            ty: "bool".into(),
            kind: None,
            locked: false,
            sticky: false,
            mirror: None,
            meta: BTreeMap::new(),
        }
    }

    #[test]
    fn variant_serialization_omits_defaults_and_keeps_field_order() {
        let cases = [
            Case {
                name: "minimal",
                variant: base(),
                want: r#"{"value":"true","type":"bool"}"#,
            },
            Case {
                name: "everything",
                variant: Variant {
                    when: Some("defined(XP_WIN)".into()),
                    kind: Some("pref".into()),
                    locked: true,
                    sticky: true,
                    mirror: Some("always".into()),
                    meta: BTreeMap::from([("rust".to_string(), "true".to_string())]),
                    ..base()
                },
                want: r#"{"when":"defined(XP_WIN)","value":"true","type":"bool","kind":"pref","locked":true,"sticky":true,"mirror":"always","meta":{"rust":"true"}}"#,
            },
        ];
        for case in cases {
            let got = serde_json::to_string(&case.variant).unwrap();
            assert_eq!(got, case.want, "{}", case.name);
            let back: Variant = serde_json::from_str(&got).unwrap();
            assert_eq!(back, case.variant, "{}", case.name);
        }
    }

    #[test]
    fn format_names_round_trip() {
        struct Case {
            format: Format,
            name: &'static str,
        }
        let cases = [
            Case {
                format: Format::PrefsJs,
                name: "prefs-js",
            },
            Case {
                format: Format::StaticYaml,
                name: "static-yaml",
            },
            Case {
                format: Format::StaticH,
                name: "static-h",
            },
            Case {
                format: Format::LookAndFeelCpp,
                name: "lookandfeel-cpp",
            },
        ];
        for c in cases {
            assert_eq!(c.format.as_str(), c.name);
            assert_eq!(c.name.parse::<Format>(), Ok(c.format));
            let json = format!("\"{}\"", c.name);
            assert_eq!(serde_json::to_string(&c.format).unwrap(), json);
            assert_eq!(serde_json::from_str::<Format>(&json).unwrap(), c.format);
        }
        let err = "nope".parse::<Format>().unwrap_err();
        assert!(err.ends_with("static-h or lookandfeel-cpp)"), "{err}");
    }

    #[test]
    fn variants_sort_unconditional_first() {
        let mut v = [
            Variant {
                when: Some("a".into()),
                ..base()
            },
            base(),
        ];
        v.sort();
        assert_eq!(v[0].when, None);
    }
}
