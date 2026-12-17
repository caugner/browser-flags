use super::{BrowserSpec, CommitConventions, VersionRule};
use crate::model::{Format, SourceSpec, Tier, Urls};

pub const REPO: &str = "https://github.com/mozilla-firefox/firefox";
pub const VERSION_PATH: &str = "browser/config/version.txt";

struct Def {
    id: &'static str,
    label: &'static str,
    format: Format,
    tier: Tier,
    paths: &'static [&'static str],
}

use Format::{LookAndFeelCpp, PrefsJs, StaticYaml};
use Tier::{Core, Extra, Legacy};

/// Registry order is significant: it is the move-pairing order.
const REGISTRY: &[Def] = &[
    Def {
        id: "static-prefs",
        label: "StaticPrefList.yaml",
        format: StaticYaml,
        tier: Core,
        paths: &[
            "modules/libpref/init/StaticPrefList.yaml",
            "modules/libpref/init/StaticPrefList.h",
        ],
    },
    Def {
        id: "all-js",
        label: "all.js",
        format: PrefsJs,
        tier: Core,
        paths: &[
            "modules/libpref/init/all.js",
            "modules/libpref/src/init/all.js",
        ],
    },
    Def {
        id: "firefox-js",
        label: "firefox.js",
        format: PrefsJs,
        tier: Core,
        paths: &[
            "browser/app/profile/firefox.js",
            "browser/app/profile/firebird.js",
        ],
    },
    Def {
        id: "geckoview-prefs-js",
        label: "geckoview-prefs.js",
        format: PrefsJs,
        tier: Core,
        paths: &["mobile/android/app/geckoview-prefs.js"],
    },
    Def {
        id: "android-mobile-js",
        label: "mobile.js (Android)",
        format: PrefsJs,
        tier: Core,
        paths: &["mobile/android/app/mobile.js"],
    },
    Def {
        id: "ios-mobile-js",
        label: "mobile.js (iOS)",
        format: PrefsJs,
        tier: Core,
        paths: &["mobile/ios/app/mobile.js"],
    },
    Def {
        id: "xul-mobile-js",
        label: "mobile.js (XUL)",
        format: PrefsJs,
        tier: Legacy,
        paths: &["mobile/xul/app/mobile.js", "mobile/app/mobile.js"],
    },
    Def {
        id: "b2g-js",
        label: "b2g.js",
        format: PrefsJs,
        tier: Legacy,
        paths: &["b2g/app/b2g.js"],
    },
    Def {
        id: "b2gdroid-js",
        label: "b2gdroid.js",
        format: PrefsJs,
        tier: Legacy,
        paths: &["mobile/android/b2gdroid/app/b2gdroid.js"],
    },
    Def {
        id: "devtools-js",
        label: "devtools.js",
        format: PrefsJs,
        tier: Extra,
        paths: &[
            "devtools/client/preferences/devtools.js",
            "devtools/client/preferences/devtools-client.js",
        ],
    },
    Def {
        id: "devtools-debugger-js",
        label: "debugger.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["devtools/client/preferences/debugger.js"],
    },
    Def {
        id: "devtools-shared-js",
        label: "devtools-shared.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["devtools/shared/preferences/devtools-shared.js"],
    },
    Def {
        id: "devtools-startup-js",
        label: "devtools-startup.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["devtools/startup/preferences/devtools-startup.js"],
    },
    Def {
        id: "webide-js",
        label: "webide.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["devtools/client/webide/preferences/webide.js"],
    },
    Def {
        id: "pdfjs-js",
        label: "PdfJsDefaultPrefs.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["toolkit/components/pdfjs/PdfJsDefaultPrefs.js"],
    },
    Def {
        id: "channel-prefs-js",
        label: "channel-prefs.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["browser/app/profile/channel-prefs.js"],
    },
    Def {
        id: "branding-official-js",
        label: "firefox-branding.js (official)",
        format: PrefsJs,
        tier: Extra,
        paths: &["browser/branding/official/pref/firefox-branding.js"],
    },
    Def {
        id: "branding-aurora-js",
        label: "firefox-branding.js (aurora)",
        format: PrefsJs,
        tier: Extra,
        paths: &["browser/branding/aurora/pref/firefox-branding.js"],
    },
    Def {
        id: "branding-nightly-js",
        label: "firefox-branding.js (nightly)",
        format: PrefsJs,
        tier: Extra,
        paths: &["browser/branding/nightly/pref/firefox-branding.js"],
    },
    Def {
        id: "branding-unofficial-js",
        label: "firefox-branding.js (unofficial)",
        format: PrefsJs,
        tier: Extra,
        paths: &["browser/branding/unofficial/pref/firefox-branding.js"],
    },
    Def {
        id: "backgroundtasks-js",
        label: "backgroundtasks.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["toolkit/components/backgroundtasks/defaults/backgroundtasks.js"],
    },
    Def {
        id: "backgroundtasks-browser-js",
        label: "backgroundtasks_browser.js",
        format: PrefsJs,
        tier: Extra,
        paths: &["toolkit/components/backgroundtasks/defaults/backgroundtasks_browser.js"],
    },
    Def {
        id: "lookandfeel",
        label: "nsXPLookAndFeel.cpp",
        format: LookAndFeelCpp,
        tier: Extra,
        paths: &[
            "widget/nsXPLookAndFeel.cpp",
            "widget/xpwidgets/nsXPLookAndFeel.cpp",
            "widget/src/xpwidgets/nsXPLookAndFeel.cpp",
        ],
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
        id: "firefox".into(),
        label: "Firefox".into(),
        repo: REPO.into(),
        git_ref: "main".into(),
        version: VersionRule::FileText(VERSION_PATH.into()),
        commits: CommitConventions::Mozilla,
        urls: Urls {
            commit: format!("{REPO}/commit/{{sha}}"),
            bug: "https://bugzilla.mozilla.org/show_bug.cgi?id={bug}".into(),
            revision: "https://phabricator.services.mozilla.com/{revision}".into(),
            file: format!("{REPO}/blob/{{sha}}/{{path}}"),
        },
        sources: sources(),
        docs: Vec::new(),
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
        assert_eq!(spec.sources.len(), 23);
        assert_eq!(paths.len(), 30);
    }

    #[test]
    fn static_source_uses_extension_for_format() {
        let spec = spec();
        let s = spec.source("static-prefs").unwrap();
        assert_eq!(s.format_for_path(&s.paths[0]), Format::StaticYaml);
        assert_eq!(s.format_for_path(&s.paths[1]), Format::StaticH);
        let a = spec.source("all-js").unwrap();
        assert_eq!(a.format_for_path(&a.paths[0]), Format::PrefsJs);
        let l = spec.source("lookandfeel").unwrap();
        assert_eq!(l.format_for_path(&l.paths[0]), Format::LookAndFeelCpp);
    }

    #[test]
    fn only_lookandfeel_is_unpaired() {
        let spec = spec();
        let unpaired: Vec<_> = spec
            .source_rules()
            .iter()
            .filter(|r| r.move_group.is_none())
            .map(|r| r.id)
            .collect();
        assert_eq!(unpaired, vec!["lookandfeel"]);
    }
}
