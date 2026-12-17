use super::{BrowserSpec, CommitConventions, DocSpec, VersionRule};
use crate::model::{Format, SourceSpec, Tier, Urls};

pub const REPO: &str = "https://github.com/chromium/chromium";

struct Def {
    id: &'static str,
    label: &'static str,
    format: Format,
    tier: Tier,
    paths: &'static [&'static str],
}

/// Registry order is significant: it is the move-pairing order.
const REGISTRY: &[Def] = &[
    Def {
        id: "blink-runtime",
        label: "runtime_enabled_features.json5",
        format: Format::BlinkJson5,
        tier: Tier::Core,
        // Newest first; `.in` paths are parsed as `blink-in`.
        paths: &[
            "third_party/blink/renderer/platform/runtime_enabled_features.json5",
            "third_party/WebKit/Source/platform/runtime_enabled_features.json5",
            "third_party/WebKit/Source/platform/RuntimeEnabledFeatures.json5",
            "third_party/WebKit/Source/platform/RuntimeEnabledFeatures.in",
            "third_party/WebKit/Source/core/page/RuntimeEnabledFeatures.in",
        ],
    },
    Def {
        id: "about-flags",
        label: "about_flags.cc",
        format: Format::AboutFlagsCc,
        tier: Tier::Core,
        paths: &["chrome/browser/about_flags.cc", "chrome/browser/labs.cc"],
    },
    Def {
        id: "flag-metadata",
        label: "flag-metadata.json",
        format: Format::FlagMetadataJson,
        tier: Tier::Extra,
        paths: &["chrome/browser/flag-metadata.json"],
    },
    Def {
        id: "flag-never-expire",
        label: "flag-never-expire-list.json",
        format: Format::FlagListJson,
        tier: Tier::Extra,
        paths: &["chrome/browser/flag-never-expire-list.json"],
    },
];

pub fn sources() -> Vec<SourceSpec> {
    REGISTRY
        .iter()
        .map(|d| SourceSpec {
            id: d.id.to_string(),
            label: d.label.to_string(),
            format: d.format,
            tier: d.tier,
            paths: d.paths.iter().map(|p| p.to_string()).collect(),
        })
        .collect()
}

pub fn spec() -> BrowserSpec {
    BrowserSpec {
        id: "chromium".into(),
        label: "Chromium".into(),
        repo: REPO.into(),
        git_ref: "main".into(),
        version: VersionRule::Milestones,
        commits: CommitConventions::Chromium,
        urls: Urls {
            commit: "https://chromium.googlesource.com/chromium/src/+/{sha}".into(),
            bug: "https://crbug.com/{bug}".into(),
            revision: "https://crrev.com/c/{revision}".into(),
            file: format!("{REPO}/blob/{{sha}}/{{path}}"),
        },
        sources: sources(),
        docs: vec![DocSpec {
            source: "about-flags".into(),
            paths: vec![
                "chrome/browser/flag_descriptions.h".into(),
                "chrome/browser/flag_descriptions.cc".into(),
            ],
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn registry_is_consistent() {
        let spec = spec();
        let ids: HashSet<_> = spec.sources.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids.len(), spec.sources.len(), "duplicate source id");
        let paths = spec.all_paths();
        let unique: HashSet<_> = paths.iter().collect();
        assert_eq!(unique.len(), paths.len(), "path listed twice");
    }

    #[test]
    fn blink_source_uses_extension_for_format() {
        let spec = spec();
        let s = spec.source("blink-runtime").unwrap();
        for path in &s.paths {
            let want = if path.ends_with(".in") {
                Format::BlinkIn
            } else {
                Format::BlinkJson5
            };
            assert_eq!(s.format_for_path(path), want, "{path}");
        }
    }
}
