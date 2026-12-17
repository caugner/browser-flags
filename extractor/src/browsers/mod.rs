pub mod chromium;
pub mod firefox;

use crate::diff::SourceRules;
pub use crate::model::{Format, SourceSpec, Tier};
use crate::model::{Meta, SCHEMA_VERSION, Sources, Urls};

/// How the browser version at a commit is determined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionRule {
    /// The trimmed content of this file; an empty or missing file means no version.
    FileText(String),
    /// Not stored per commit: derived from commit positions and the milestone table, as release
    /// tags appear after the commits they label.
    Milestones,
}

/// How bugs, revisions and backouts are read from commit messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitConventions {
    /// Bugzilla bugs in the subject, Phabricator revisions in the body.
    Mozilla,
    /// Bugs in `Bug:`/`Fixed:`/`BUG=` trailers, Gerrit revisions, commit positions.
    Chromium,
}

/// Static description of a tracked browser: where its history lives and how to link to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserSpec {
    pub id: String,
    pub label: String,
    pub repo: String,
    pub git_ref: String,
    pub version: VersionRule,
    pub commits: CommitConventions,
    pub urls: Urls,
    /// In registry order, which is also the move-pairing order.
    pub sources: Vec<SourceSpec>,
    pub docs: Vec<DocSpec>,
}

/// Companion files that hold the texts behind a source's `doc_refs`. Read only at the ref, so
/// they never produce events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocSpec {
    pub source: String,
    /// Every existing path is read; a symbol defined in several keeps the first.
    pub paths: Vec<String>,
}

impl BrowserSpec {
    pub fn source(&self, id: &str) -> Option<&SourceSpec> {
        self.sources.iter().find(|s| s.id == id)
    }

    pub fn source_ids(&self) -> Vec<&str> {
        self.sources.iter().map(|s| s.id.as_str()).collect()
    }

    /// The diff rules of each source, in registry order.
    pub fn source_rules(&self) -> Vec<SourceRules<'_>> {
        self.sources
            .iter()
            .map(|s| SourceRules {
                id: &s.id,
                move_group: s.format.move_group(),
                meta: s.format.meta_rule(),
            })
            .collect()
    }

    /// Every path of every source, in registry order (the pathspec for `rev-list`).
    pub fn all_paths(&self) -> Vec<&str> {
        self.sources
            .iter()
            .flat_map(|s| s.paths.iter().map(String::as_str))
            .collect()
    }

    pub fn sources_file(&self) -> Sources {
        Sources {
            schema: SCHEMA_VERSION,
            sources: self.sources.clone(),
        }
    }

    pub fn meta(&self, last_commit: &str, last_commit_date: &str, version: &str) -> Meta {
        Meta {
            schema: SCHEMA_VERSION,
            browser: self.id.clone(),
            label: self.label.clone(),
            repo: self.repo.clone(),
            git_ref: self.git_ref.clone(),
            last_commit: last_commit.to_string(),
            last_commit_date: last_commit_date.to_string(),
            version: version.to_string(),
            urls: self.urls.clone(),
        }
    }
}

pub fn get(id: &str) -> Option<BrowserSpec> {
    match id {
        "firefox" => Some(firefox::spec()),
        "chromium" => Some(chromium::spec()),
        _ => None,
    }
}
