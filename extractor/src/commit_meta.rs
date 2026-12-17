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

/// Builds the stored record; `date` is the committer time as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn record(
    conventions: CommitConventions,
    info: &CommitInfo,
    version: Option<String>,
    events: u32,
) -> CommitRecord {
    let (bugs, revision, backout) = match conventions {
        CommitConventions::Mozilla => (
            parse_bugs(&info.subject),
            parse_revision(&info.body),
            is_backout(&info.subject),
        ),
    };
    CommitRecord {
        sha: info.sha.clone(),
        date: iso_datetime(info.time),
        subject: clean_subject(&info.subject),
        bugs,
        revision,
        version,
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
