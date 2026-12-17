//! Chromium milestones: the trunk commit each milestone branched from, so a commit position maps
//! to the first milestone that contains it. Derived from release tags `<N>.0.<build>.0` and the
//! `chromium-releases` log; never stored in event shards, as tags appear after their commits.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use anyhow::{Context, Result};
use rayon::prelude::*;
use regex::Regex;

use crate::commit_meta;
use crate::git::Git;
use crate::model::{FlagsFile, Milestone, MilestonesFile, SCHEMA_VERSION, Shard};
use crate::week::iso_datetime;

/// `Chromium 159 (159.0.8154.100)` or `Chromium 120.0.6099 (120.0.6099.9)`; the oldest releases
/// have a commit sha in parentheses.
static RELEASE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^release: Chromium (\d+)(?:\.0\.(\d+))? \((?:(\d+)\.0\.(\d+)\.\d+|[0-9a-f]{40})\)$",
    )
    .unwrap()
});
static BRANCH_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)\.0\.(\d+)\.0$").unwrap());

fn release(subject: &str) -> Option<(u32, u32)> {
    let c = RELEASE.captures(subject)?;
    let n: u32 = c[1].parse().ok()?;
    if let Some(major) = c.get(3)
        && major.as_str().parse::<u32>().ok()? != n
    {
        return None;
    }
    let build = c.get(2).or(c.get(4))?.as_str().parse().ok()?;
    Some((n, build))
}

/// Milestone to (build, stable date) from `<YYYY-MM-DD>\t<subject>` lines of the releases log.
pub fn parse_releases(lines: &[String]) -> BTreeMap<u32, (u32, String)> {
    let mut out = BTreeMap::new();
    for line in lines {
        let Some((date, subject)) = line.split_once('\t') else {
            continue;
        };
        if let Some((n, build)) = release(subject.trim()) {
            // The log is newest first; the oldest release of a milestone has its stable date.
            out.insert(n, (build, date.to_string()));
        }
    }
    out
}

/// Milestone to its builds from tags like `120.0.6099.0`.
pub fn parse_branch_tags(tags: &[String]) -> BTreeMap<u32, BTreeSet<u32>> {
    let mut out: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for tag in tags {
        if let Some(c) = BRANCH_TAG.captures(tag)
            && let (Ok(n), Ok(build)) = (c[1].parse(), c[2].parse())
        {
            out.entry(n).or_default().insert(build);
        }
    }
    out
}

/// The branch build of each milestone: the stable release's build when it has a `N.0.B.0` tag;
/// for a milestone without a release but with tags of a later one (branched, not yet stable),
/// its highest `N.0.B.0` build. The highest milestone is still on trunk and has none.
pub fn branch_builds(
    releases: &BTreeMap<u32, (u32, String)>,
    tags: &BTreeMap<u32, BTreeSet<u32>>,
) -> Vec<(u32, u32, Option<String>)> {
    let newest = tags.keys().next_back().copied().unwrap_or(0);
    let mut out = Vec::new();
    for (&n, builds) in tags {
        match releases.get(&n) {
            Some((build, date)) if builds.contains(build) => {
                out.push((n, *build, Some(date.clone())));
            }
            Some(_) => {}
            None if n < newest => {
                if let Some(&max) = builds.iter().next_back() {
                    out.push((n, max, None));
                }
            }
            None => {}
        }
    }
    out
}

/// Computes the table from the release tags in `git` and the log of `releases` at `releases_ref`.
pub fn compute(
    git: &Git,
    git_ref: &str,
    releases: &Git,
    releases_ref: &str,
) -> Result<MilestonesFile> {
    let release_lines = releases
        .log_lines(releases_ref, "%ad%x09%s", &["--date=short"])
        .context("reading the chromium-releases log")?;
    let tags = git.tags("*.0.*.0")?;
    let builds = branch_builds(&parse_releases(&release_lines), &parse_branch_tags(&tags));
    let head = git.resolve(git_ref)?;
    let bases: Vec<String> = builds
        .par_iter()
        .map(|(n, build, _)| {
            let tag = format!("{n}.0.{build}.0");
            git.merge_base(&format!("{tag}^{{commit}}"), &head)
                .with_context(|| format!("merge-base of {tag} and {git_ref}"))
        })
        .collect::<Result<_>>()?;
    let mut reader = git.commit_reader()?;
    let mut milestones = Vec::new();
    for ((n, build, stable_date), bp) in builds.into_iter().zip(bases) {
        let info = reader.read(&bp)?;
        let Some(position) = commit_meta::chromium::parse_position(&info.body) else {
            eprintln!("warning: branch point {bp} of milestone {n} has no commit position");
            continue;
        };
        milestones.push(Milestone {
            milestone: n,
            build,
            branch_point: bp,
            position,
            branch_date: iso_datetime(info.time),
            stable_date,
        });
    }
    Ok(MilestonesFile {
        schema: SCHEMA_VERSION,
        browser: "chromium".into(),
        milestones,
    })
}

impl MilestonesFile {
    /// The milestone that first ships a commit at `position`: the lowest milestone whose branch
    /// point is at or after it, else the trunk milestone after the newest branch.
    pub fn milestone_of(&self, position: u64) -> Option<u32> {
        let newest = self.milestones.iter().map(|m| m.milestone).max()?;
        Some(
            self.milestones
                .iter()
                .filter(|m| m.position >= position)
                .map(|m| m.milestone)
                .min()
                .unwrap_or(newest + 1),
        )
    }

    /// The milestone in development on trunk.
    pub fn trunk(&self) -> Option<u32> {
        self.milestones
            .iter()
            .map(|m| m.milestone)
            .max()
            .map(|n| n + 1)
    }

    /// Sets the version of every ref in `flags` from the commit position stored in `shards`.
    pub fn label(&self, flags: &mut FlagsFile, shards: &[Shard]) {
        let positions: HashMap<&str, u64> = shards
            .iter()
            .flat_map(|s| s.commits.iter())
            .filter_map(|c| Some((c.sha.as_str(), c.position?)))
            .collect();
        for flag in &mut flags.flags {
            for r in [&mut flag.first, &mut flag.last, &mut flag.removed]
                .into_iter()
                .flatten()
            {
                r.version = positions
                    .get(r.commit.as_str())
                    .and_then(|&p| self.milestone_of(p))
                    .map(|n| n.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn releases_keep_build_and_oldest_date() {
        let got = parse_releases(&lines(&[
            "2026-12-08\trelease: Chromium 159 (159.0.8154.100)",
            "2026-10-20\trelease: Chromium 158 (158.0.8100.59)",
            "2026-10-13\trelease: Chromium 158 (158.0.8100.52)",
            "2023-12-05\trelease: Chromium 120.0.6099 (120.0.6099.9)",
            "2010-10-19\trelease: Chromium 7.0.517 (7.0.517.9)",
            "2009-05-21\trelease: Chromium 2.0.172 (8205209f3b57a69fe811f18771a533bf01407d7f)",
            "2026-01-01\tchore: update README",
            "2026-01-02\trelease: Chromium 7 (8.0.1.2)",
        ]));
        assert_eq!(
            got,
            BTreeMap::from([
                (2, (172, "2009-05-21".to_string())),
                (7, (517, "2010-10-19".to_string())),
                (120, (6099, "2023-12-05".to_string())),
                (158, (8100, "2026-10-13".to_string())),
                (159, (8154, "2026-12-08".to_string())),
            ])
        );
    }

    #[test]
    fn branch_build_rules() {
        struct Case {
            name: &'static str,
            releases: &'static [(u32, u32)],
            tags: &'static [&'static str],
            want: &'static [(u32, u32, bool)],
        }
        let cases = [
            Case {
                name: "release build wins over the highest canary tag",
                releases: &[(120, 6099)],
                tags: &["120.0.6099.0", "120.0.6100.0", "121.0.6101.0"],
                want: &[(120, 6099, true)],
            },
            Case {
                name: "branched but unreleased takes the highest tag",
                releases: &[],
                tags: &["160.0.8155.0", "160.0.8190.0", "161.0.8196.0"],
                want: &[(160, 8190, false)],
            },
            Case {
                name: "trunk milestone has no branch",
                releases: &[(159, 8154)],
                tags: &["159.0.8154.0", "160.0.8155.0"],
                want: &[(159, 8154, true)],
            },
            Case {
                name: "release without its branch tag is skipped",
                releases: &[(82, 4100)],
                tags: &["82.0.4000.0", "83.0.4103.0"],
                want: &[],
            },
        ];
        for case in cases {
            let releases = case
                .releases
                .iter()
                .map(|&(n, b)| (n, (b, "2026-01-01".to_string())))
                .collect();
            let got: Vec<_> = branch_builds(&releases, &parse_branch_tags(&lines(case.tags)))
                .into_iter()
                .map(|(n, b, d)| (n, b, d.is_some()))
                .collect();
            assert_eq!(got, case.want, "{}", case.name);
        }
    }

    fn file(rows: &[(u32, u64)]) -> MilestonesFile {
        MilestonesFile {
            schema: 1,
            browser: "chromium".into(),
            milestones: rows
                .iter()
                .map(|&(milestone, position)| Milestone {
                    milestone,
                    build: 0,
                    branch_point: String::new(),
                    position,
                    branch_date: String::new(),
                    stable_date: None,
                })
                .collect(),
        }
    }

    #[test]
    fn milestone_of_position() {
        let f = file(&[(104, 1000), (105, 1012), (106, 1030)]);
        let cases = [
            ("before the first branch point", 10, Some(104)),
            ("at a branch point", 1012, Some(105)),
            ("between branch points", 1013, Some(106)),
            ("after the newest branch point", 1031, Some(107)),
        ];
        for (name, position, want) in cases {
            assert_eq!(f.milestone_of(position), want, "{name}");
        }
        assert_eq!(f.trunk(), Some(107));
        assert_eq!(file(&[]).milestone_of(5), None);
    }
}
