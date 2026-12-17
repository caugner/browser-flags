use std::sync::LazyLock;

use regex::Regex;

use crate::browsers::CommitConventions;
use crate::git::CommitInfo;
use crate::model::CommitRecord;
use crate::week::iso_datetime;

const SUBJECT_MAX_CHARS: usize = 300;

static BUG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bbug[\s#:-]*(\d{1,7})\b").unwrap());
static BUG_OLD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[\s;(])b=(\d{5,7})\b").unwrap());
static BACKOUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*(revert\b|back(ed|ing)?[\s-]*out\b|backout\b)").unwrap());
static REVERTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"This reverts commit ([0-9a-f]{40})").unwrap());
static REVISION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Differential Revision: https://phabricator\.services\.mozilla\.com/(D\d+)")
        .unwrap()
});

/// The pattern used to redact emails from stored text; `validate` reuses it to prove nothing is left.
pub static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}").unwrap()
});

/// Bug numbers in the subject (`bug N`, `b=N`), deduplicated, in order of appearance.
pub fn parse_bugs(subject: &str) -> Vec<u64> {
    let mut found: Vec<(usize, u64)> = BUG
        .captures_iter(subject)
        .chain(BUG_OLD.captures_iter(subject))
        .filter_map(|c| {
            let m = c.get(1)?;
            Some((m.start(), m.as_str().parse().ok()?))
        })
        .collect();
    found.sort();
    let mut bugs = Vec::new();
    for (_, bug) in found {
        if !bugs.contains(&bug) {
            bugs.push(bug);
        }
    }
    bugs
}

pub fn is_backout(subject: &str) -> bool {
    BACKOUT.is_match(subject)
}

/// 40-hex shas from `This reverts commit <sha>` lines in the body.
pub fn parse_reverts(body: &str) -> Vec<String> {
    let mut reverts: Vec<String> = Vec::new();
    for c in REVERTS.captures_iter(body) {
        let sha = c[1].to_string();
        if !reverts.contains(&sha) {
            reverts.push(sha);
        }
    }
    reverts
}

/// The last `Differential Revision: .../(D\d+)` in the body.
pub fn parse_revision(body: &str) -> Option<String> {
    REVISION
        .captures_iter(body)
        .last()
        .map(|c| c[1].to_string())
}

pub fn redact_emails(text: &str) -> String {
    EMAIL.replace_all(text, "[email]").into_owned()
}

/// Redacted first line, truncated to 300 characters.
pub fn clean_subject(subject: &str) -> String {
    let first = subject.lines().next().unwrap_or("").trim();
    redact_emails(first)
        .chars()
        .take(SUBJECT_MAX_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Chromium (Gerrit) commit message trailers.
///
/// Only numbers are captured from anchored trailer lines, so reviewer emails never reach the output.
pub mod chromium {
    use std::sync::LazyLock;

    use regex::Regex;

    static BUG_LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^(?:Bug|BUG|Fixed|FIXED)[ \t]*[:=][ \t]*([^\r\n]*)$").unwrap()
    });
    static BUG_PUBLIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(?:(\d{1,10})|chromium:(\d{1,10})|(?:https?://)?crbug(?:\.com)?/(?:chromium/)?(\d{1,10})/?|https?://(?:code\.google\.com/p|bugs\.chromium\.org/p)/chromium/issues/detail\?id=(\d{1,10}))$",
        )
        .unwrap()
    });
    // Tokens that are valid in a bug list but not public Chromium bugs (`b:N`, `v8:N`, `none`, URLs).
    static BUG_OTHER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:[a-z][\w-]*:\S+|b/\d+|none|n/a|https?://\S+)$").unwrap()
    });
    static REVIEWED_ON: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?m)^Reviewed-on:[ \t]*https://chromium-review\.googlesource\.com/(?:c/\S+/\+/)?(\d+)[ \t\r]*$",
        )
        .unwrap()
    });
    static COMMIT_POSITION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^Cr-Commit-Position:[ \t]*refs/heads/(?:main|master)@\{#(\d+)\}[ \t\r]*$")
            .unwrap()
    });
    static SVN_ID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?m)^git-svn-id:[ \t]*(?:svn://svn\.chromium\.org/chrome|http://src\.chromium\.org/svn)/trunk/src@(\d+)[ \t]+\S+[ \t\r]*$",
        )
        .unwrap()
    });

    /// Public bug numbers from `Bug:`, `Fixed:` and `BUG=` trailers, deduplicated, in order of appearance.
    pub fn parse_bugs(body: &str) -> Vec<u64> {
        let mut bugs = Vec::new();
        for line in BUG_LINE.captures_iter(body) {
            // Stop at the first token of an unknown shape so prose such as "Fixed: crash on exit" yields nothing.
            for token in line[1].split(|c: char| c == ',' || c.is_whitespace()) {
                let token = token.trim_end_matches(['.', ';']);
                if token.is_empty() {
                    continue;
                }
                if let Some(c) = BUG_PUBLIC.captures(token) {
                    let bug = c
                        .iter()
                        .skip(1)
                        .flatten()
                        .next()
                        .and_then(|m| m.as_str().parse::<u64>().ok());
                    if let Some(bug) = bug
                        && !bugs.contains(&bug)
                    {
                        bugs.push(bug);
                    }
                } else if !BUG_OTHER.is_match(token) {
                    break;
                }
            }
        }
        bugs
    }

    /// The last Gerrit change number from `Reviewed-on: https://chromium-review.googlesource.com/c/<project>/+/N`.
    pub fn parse_revision(body: &str) -> Option<String> {
        REVIEWED_ON
            .captures_iter(body)
            .last()
            .map(|c| c[1].to_string())
    }

    /// `Cr-Commit-Position: refs/heads/(main|master)@{#N}`, else the svn revision of `git-svn-id`.
    ///
    /// No commit carries both, so the order only matters for malformed messages.
    pub fn parse_position(body: &str) -> Option<u64> {
        [&*COMMIT_POSITION, &*SVN_ID].iter().find_map(|re| {
            re.captures_iter(body)
                .last()
                .and_then(|c| c[1].parse().ok())
        })
    }
}

/// Builds the stored record; `date` is the committer time as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn record(
    conventions: CommitConventions,
    info: &CommitInfo,
    version: Option<String>,
    events: u32,
) -> CommitRecord {
    let (bugs, revision, backout, position) = match conventions {
        CommitConventions::Mozilla => (
            parse_bugs(&info.subject),
            parse_revision(&info.body),
            is_backout(&info.subject),
            None,
        ),
        CommitConventions::Chromium => (
            chromium::parse_bugs(&info.body),
            chromium::parse_revision(&info.body),
            is_backout(&info.subject),
            chromium::parse_position(&info.body),
        ),
    };
    CommitRecord {
        sha: info.sha.clone(),
        date: iso_datetime(info.time),
        subject: clean_subject(&info.subject),
        bugs,
        revision,
        version,
        position,
        backout,
        reverts: parse_reverts(&info.body),
        events,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BugCase {
        name: &'static str,
        subject: &'static str,
        bugs: &'static [u64],
        backout: bool,
    }

    #[test]
    fn subjects() {
        let cases = [
            BugCase {
                name: "plain",
                subject: "Bug 1853701: Enable `:has` on Nightly. r=emilio",
                bugs: &[1853701],
                backout: false,
            },
            BugCase {
                name: "dash separator",
                subject: "Bug 1602880 - Rename dom.webgpu.enable. r=jimb",
                bugs: &[1602880],
                backout: false,
            },
            BugCase {
                name: "lowercase and hash",
                subject: "fix bug #123456 and bug:654321",
                bugs: &[123456, 654321],
                backout: false,
            },
            BugCase {
                name: "deduplicates in order of appearance",
                subject: "Bug 5 - part of bug 7, see bug 5 again",
                bugs: &[5, 7],
                backout: false,
            },
            BugCase {
                name: "old b= form",
                subject: "Add pref for foo; b=874781; r=bar",
                bugs: &[874781],
                backout: false,
            },
            BugCase {
                name: "b= needs a separator before it",
                subject: "feature=874781 and ab=874781",
                bugs: &[],
                backout: false,
            },
            BugCase {
                name: "b= with too few digits",
                subject: "something b=1234",
                bugs: &[],
                backout: false,
            },
            BugCase {
                name: "bug and b= mixed keep textual order",
                subject: "b=111111 relates to Bug 222",
                bugs: &[111111, 222],
                backout: false,
            },
            BugCase {
                name: "eight digit number is not a bug",
                subject: "Bug 12345678 oops",
                bugs: &[],
                backout: false,
            },
            BugCase {
                name: "hg backout",
                subject: "Backed out changeset 0123456789ab (bug 1853701) for failures",
                bugs: &[1853701],
                backout: true,
            },
            BugCase {
                name: "git revert",
                subject: "Revert \"Bug 1853701: Enable `:has` on Nightly. r=emilio\"",
                bugs: &[1853701],
                backout: true,
            },
            BugCase {
                name: "backout chanset",
                subject: "Backout chanset 0123456789ab (bug 42)",
                bugs: &[42],
                backout: true,
            },
            BugCase {
                name: "backout sha",
                subject: "backout 0123456789ab Bug 77",
                bugs: &[77],
                backout: true,
            },
            BugCase {
                name: "backing out",
                subject: "Backing out bug 99",
                bugs: &[99],
                backout: true,
            },
            BugCase {
                name: "back out with spaces",
                subject: "Back out Bug 100 for bustage",
                bugs: &[100],
                backout: true,
            },
            BugCase {
                name: "reverting is not a backout prefix",
                subject: "Bug 5 - Add a Revert button",
                bugs: &[5],
                backout: false,
            },
            BugCase {
                name: "no bug",
                subject: "Merge mozilla-central to autoland",
                bugs: &[],
                backout: false,
            },
        ];
        for case in cases {
            assert_eq!(parse_bugs(case.subject), case.bugs, "{}", case.name);
            assert_eq!(is_backout(case.subject), case.backout, "{}", case.name);
        }
    }

    struct RedactCase {
        name: &'static str,
        input: &'static str,
        want: &'static str,
    }

    #[test]
    fn redaction() {
        let cases = [
            RedactCase {
                name: "svg false positive stays",
                input: "Revert \"Bug 2072527\" for reftest failures @use-01-extref.svg.",
                want: "Revert \"Bug 2072527\" for reftest failures @use-01-extref.svg.",
            },
            RedactCase {
                name: "real email",
                input: "Bug 1 - patch by Jane.Doe+tag@mail.example.com r=foo",
                want: "Bug 1 - patch by [email] r=foo",
            },
            RedactCase {
                name: "two emails",
                input: "a@b.org and c@d.io",
                want: "[email] and [email]",
            },
            RedactCase {
                name: "no email",
                input: "r=foo@bar",
                want: "r=foo@bar",
            },
        ];
        for case in cases {
            assert_eq!(redact_emails(case.input), case.want, "{}", case.name);
            assert!(!EMAIL.is_match(&redact_emails(case.input)), "{}", case.name);
        }
    }

    #[test]
    fn subject_is_first_line_redacted_and_truncated() {
        assert_eq!(clean_subject("a@b.org fix\nsecond line"), "[email] fix");
        let long = "x".repeat(400);
        assert_eq!(clean_subject(&long).chars().count(), 300);
    }

    struct BodyCase {
        name: &'static str,
        body: &'static str,
        reverts: Vec<String>,
        revision: Option<&'static str>,
    }

    #[test]
    fn body_fields() {
        let sha_a = "a".repeat(40);
        let sha_b = "b".repeat(40);
        let cases = [
            BodyCase {
                name: "revert and revision",
                body: "This reverts commit aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.\n\nDifferential Revision: https://phabricator.services.mozilla.com/D188384",
                reverts: vec![sha_a],
                revision: Some("D188384"),
            },
            BodyCase {
                name: "last revision wins, reverts deduplicated",
                body: "Differential Revision: https://phabricator.services.mozilla.com/D1\n\
                       This reverts commit bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n\
                       This reverts commit bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n\
                       Differential Revision: https://phabricator.services.mozilla.com/D2",
                reverts: vec![sha_b],
                revision: Some("D2"),
            },
            BodyCase {
                name: "short sha is ignored",
                body: "This reverts commit abc123",
                reverts: vec![],
                revision: None,
            },
        ];
        for case in cases {
            assert_eq!(parse_reverts(case.body), case.reverts, "{}", case.name);
            assert_eq!(
                parse_revision(case.body).as_deref(),
                case.revision,
                "{}",
                case.name
            );
        }
    }

    struct ChromiumCase {
        name: &'static str,
        body: &'static str,
        bugs: &'static [u64],
        revision: Option<&'static str>,
        position: Option<u64>,
    }

    #[test]
    fn chromium_trailers() {
        let cases = [
            ChromiumCase {
                name: "modern gerrit commit",
                body: "Enable Foo\n\nBody text.\n\nBug: 669058\nChange-Id: I48ef\nReviewed-on: https://chromium-review.googlesource.com/c/chromium/src/+/3696276\nCr-Commit-Position: refs/heads/main@{#1015831}\n",
                bugs: &[669058],
                revision: Some("3696276"),
                position: Some(1015831),
            },
            ChromiumCase {
                name: "chromium prefix, comma list without spaces",
                body: "Bug: chromium:1,chromium:2,chromium:3",
                bugs: &[1, 2, 3],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "internal and other trackers skipped",
                body: "Bug: b:111, 222, v8:333, skia:444, angleproject:5, b/66, webrtc:7, 888",
                bugs: &[222, 888],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "space separated and crbug urls",
                body: "Bug: 1 2 crbug.com/3 https://crbug.com/4 https://crbug.com/chromium/5 https://example.com/6",
                bugs: &[1, 2, 3, 4, 5],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "Fixed trailer and trailing period",
                body: "Fixed: 10, 11.\nFixed: b:12",
                bugs: &[10, 11],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "old BUG= style",
                body: "BUG=123,456\n",
                bugs: &[123, 456],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "old BUG= with prefix, spaces and old issue url",
                body: "BUG=chromium:7, 8\nBUG= http://code.google.com/p/chromium/issues/detail?id=9\nBUG=chromium-os:10\nBUG=nativeclient:11",
                bugs: &[7, 8, 9],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "none and n/a",
                body: "BUG=none\nBug: None\nBug: N/A\nBUG=\nBUG= none",
                bugs: &[],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "dedup keeps order across lines",
                body: "Bug: 5, 3, 5\nFixed: 3, 1",
                bugs: &[5, 3, 1],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "only at line start, prose ignored",
                body: "See Bug: 42 for details\nFixed: crash on exit 77\n  Bug: 9\nDebug: 8",
                bugs: &[],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "rietveld review url is not a revision",
                body: "BUG=370696\n\nReview URL: https://codereview.chromium.org/309143002\n\nCr-Commit-Position: refs/heads/master@{#306144}",
                bugs: &[370696],
                revision: None,
                position: Some(306144),
            },
            ChromiumCase {
                name: "rietveld Review-Url ignored",
                body: "Review-Url: https://codereview.chromium.org/2000000001",
                bugs: &[],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "old gerrit url form, last wins",
                body: "Reviewed-on: https://chromium-review.googlesource.com/1234\nReviewed-on: https://chromium-review.googlesource.com/c/chromium/src/+/5678",
                bugs: &[],
                revision: Some("5678"),
                position: None,
            },
            ChromiumCase {
                name: "other gerrit hosts ignored",
                body: "Reviewed-on: https://chrome-internal-review.googlesource.com/c/foo/+/99",
                bugs: &[],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "branch-heads position ignored",
                body: "Cr-Commit-Position: refs/branch-heads/5000@{#12}\nCr-Branched-From: abc-refs/heads/main@{#1000000}",
                bugs: &[],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "git-svn-id fallback",
                body: "BUG=1\n\ngit-svn-id: svn://svn.chromium.org/chrome/trunk/src@274040 0039d316-1c4b-4281-b951-d872f2087c98",
                bugs: &[1],
                revision: None,
                position: Some(274040),
            },
            ChromiumCase {
                name: "git-svn-id on the old src.chromium.org host",
                body: "git-svn-id: http://src.chromium.org/svn/trunk/src@4242 0039d316-1c4b-4281-b951-d872f2087c98",
                bugs: &[],
                revision: None,
                position: Some(4242),
            },
            ChromiumCase {
                name: "blink and branch svn ids ignored",
                body: "git-svn-id: svn://svn.chromium.org/blink/trunk@1 bbb929c8-8fbe-4397-9dbb-9b2b20218538\ngit-svn-id: svn://svn.chromium.org/chrome/branches/1500/src@2 0039d316-1c4b-4281-b951-d872f2087c98",
                bugs: &[],
                revision: None,
                position: None,
            },
            ChromiumCase {
                name: "Cr-Commit-Position wins over git-svn-id",
                body: "git-svn-id: svn://svn.chromium.org/chrome/trunk/src@100 0039d316-1c4b-4281-b951-d872f2087c98\nCr-Commit-Position: refs/heads/master@{#200}",
                bugs: &[],
                revision: None,
                position: Some(200),
            },
            ChromiumCase {
                name: "last position wins",
                body: "Cr-Commit-Position: refs/heads/main@{#1}\nCr-Commit-Position: refs/heads/main@{#2}",
                bugs: &[],
                revision: None,
                position: Some(2),
            },
            ChromiumCase {
                name: "email-bearing trailers leak nothing",
                body: "Bug: 5\nReviewed-by: Jane Doe <jane@example.com>\nCommit-Queue: Jane Doe <jane@example.com>\nOwners-Override: Jane Doe <jane@example.com>\nReviewed-on: https://chromium-review.googlesource.com/c/chromium/src/+/77\nCr-Commit-Position: refs/heads/main@{#88}",
                bugs: &[5],
                revision: Some("77"),
                position: Some(88),
            },
        ];
        for case in cases {
            assert_eq!(chromium::parse_bugs(case.body), case.bugs, "{}", case.name);
            assert_eq!(
                chromium::parse_revision(case.body).as_deref(),
                case.revision,
                "{}",
                case.name
            );
            assert_eq!(
                chromium::parse_position(case.body),
                case.position,
                "{}",
                case.name
            );
        }
    }

    #[test]
    fn record_with_chromium_conventions() {
        let info = CommitInfo {
            sha: "c".repeat(40),
            parents: vec![],
            time: 1_695_055_514,
            subject: "Revert \"Enable CSSPseudoHas\"".into(),
            body: format!(
                "This reverts commit {}.\n\nBug: 669058\nReviewed-by: Jane Doe <jane@example.com>\nReviewed-on: https://chromium-review.googlesource.com/c/chromium/src/+/3700000\nCr-Commit-Position: refs/heads/main@{{#1016000}}\n",
                "a".repeat(40)
            ),
        };
        let rec = record(CommitConventions::Chromium, &info, None, 1);
        assert!(rec.backout);
        assert_eq!(rec.reverts, vec!["a".repeat(40)]);
        assert_eq!(rec.bugs, vec![669058]);
        assert_eq!(rec.revision.as_deref(), Some("3700000"));
        assert_eq!(rec.position, Some(1016000));
    }

    #[test]
    fn record_combines_fields() {
        let info = CommitInfo {
            sha: "c".repeat(40),
            parents: vec![],
            time: 1_695_055_514,
            subject: "Revert \"Bug 9 - x\"".into(),
            body: format!("This reverts commit {}", "a".repeat(40)),
        };
        let rec = record(CommitConventions::Mozilla, &info, Some("120.0a1".into()), 3);
        assert_eq!(rec.date, "2023-09-18T16:45:14Z");
        assert_eq!(rec.bugs, vec![9]);
        assert!(rec.backout);
        assert_eq!(rec.reverts, vec!["a".repeat(40)]);
        assert_eq!(rec.version.as_deref(), Some("120.0a1"));
        assert_eq!(rec.events, 3);
    }
}
