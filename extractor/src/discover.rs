//! Maintainer helper: lists pref files in history that the registry does not cover yet.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;

use crate::browsers;
use crate::git::Git;

const MIN_PREF_LINES: usize = 20;

static PREF_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:sticky_pref|user_pref|lockPref|localDefPref|defaultPref|pref)\s*\(")
        .unwrap()
});

#[derive(Debug, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub pref_lines: usize,
    pub commit: String,
}

/// Name patterns from the plan: `*pref*.js`, `*/profile/*.js`, `*/app/*.js`, `*/defaults/**.js`.
pub fn looks_like_pref_file(path: &str) -> bool {
    if !path.ends_with(".js") {
        return false;
    }
    let file = path.rsplit('/').next().unwrap_or(path);
    file.contains("pref")
        || path.contains("/profile/")
        || path.contains("/app/")
        || path.contains("/defaults/")
}

pub fn discover(repo: &std::path::Path, browser: &str) -> Result<(Vec<Candidate>, Vec<String>)> {
    let spec =
        browsers::get(browser).ok_or_else(|| anyhow::anyhow!("unknown browser `{browser}`"))?;
    // The name patterns, pref-line regex and moz.build scan are Firefox conventions.
    if spec.id != "firefox" {
        anyhow::bail!("discover supports only firefox, not `{browser}`");
    }
    let known: HashSet<&str> = spec.all_paths().into_iter().collect();
    let git = Git::new(repo);

    // Newest first, so the last entry per path is the oldest add.
    let mut oldest: HashMap<String, String> = HashMap::new();
    for (path, sha) in git.added_paths()? {
        if looks_like_pref_file(&path) && !known.contains(path.as_str()) {
            oldest.insert(path, sha);
        }
    }

    let mut resolver = git.path_resolver()?;
    let mut blobs = git.blob_reader()?;
    let mut found = Vec::new();
    for (path, commit) in oldest {
        let Some(oid) = resolver.resolve(&commit, &path)? else {
            continue;
        };
        let text = blobs.read(&oid)?;
        let pref_lines = text.lines().filter(|l| PREF_LINE.is_match(l)).count();
        if pref_lines >= MIN_PREF_LINES {
            found.push(Candidate {
                path,
                pref_lines,
                commit,
            });
        }
    }
    found.sort_by(|a, b| (b.pref_lines, &a.path).cmp(&(a.pref_lines, &b.path)));
    let moz_build = git.grep("HEAD", r"JS_PREFERENCE(_PP)?_FILES", "*moz.build")?;
    Ok((found, moz_build))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Case {
        name: &'static str,
        path: &'static str,
        want: bool,
    }

    #[test]
    fn name_patterns() {
        let cases = [
            Case {
                name: "pref in file name",
                path: "toolkit/foo/some-prefs.js",
                want: true,
            },
            Case {
                name: "profile dir",
                path: "browser/app/profile/x.js",
                want: true,
            },
            Case {
                name: "app dir",
                path: "mobile/foo/app/mobile.js",
                want: true,
            },
            Case {
                name: "defaults dir",
                path: "toolkit/components/x/defaults/x.js",
                want: true,
            },
            Case {
                name: "other js",
                path: "toolkit/components/x/Y.js",
                want: false,
            },
            Case {
                name: "not js",
                path: "browser/app/profile/readme.txt",
                want: false,
            },
        ];
        for case in cases {
            assert_eq!(looks_like_pref_file(case.path), case.want, "{}", case.name);
        }
    }

    #[test]
    fn pref_lines() {
        assert!(PREF_LINE.is_match("pref(\"a\", true);"));
        assert!(PREF_LINE.is_match("  sticky_pref (\"a\", true);"));
        assert!(!PREF_LINE.is_match("// pref(\"a\", true);"));
    }
}
