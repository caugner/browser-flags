use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::model::{Action, Status};
use crate::store;

/// Human-readable summary of every browser dataset below `data`.
pub fn stats(data: &Path) -> Result<String> {
    let mut out = String::new();
    let mut names: Vec<String> = fs::read_dir(data)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("meta.json").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for browser in names {
        browser_stats(data, &browser, &mut out)?;
    }
    Ok(out)
}

fn browser_stats(data: &Path, browser: &str, out: &mut String) -> Result<()> {
    let meta = store::read_meta(data, browser)?;
    writeln!(out, "== {browser} ==")?;
    if let Some(meta) = &meta {
        writeln!(
            out,
            "last commit: {} ({})",
            meta.last_commit, meta.last_commit_date
        )?;
    }

    if let Some(flags) = store::read_flags(data, browser)? {
        let active = flags
            .flags
            .iter()
            .filter(|f| f.status == Status::Active)
            .count();
        writeln!(
            out,
            "flags: {} total, {active} active, {} removed",
            flags.flags.len(),
            flags.flags.len() - active
        )?;
        let mut per_source: BTreeMap<&str, usize> = BTreeMap::new();
        for f in flags.flags.iter().filter(|f| f.status == Status::Active) {
            for s in &f.sources {
                *per_source.entry(s).or_default() += 1;
            }
        }
        writeln!(out, "active flags per source at HEAD:")?;
        for (source, n) in per_source {
            writeln!(out, "  {source:<28} {n}")?;
        }
    }

    let files = store::shard_files(data, browser)?;
    let bytes: u64 = files
        .iter()
        .filter_map(|f| fs::metadata(f).ok())
        .map(|m| m.len())
        .sum();
    let shards = store::read_shards(data, browser)?;
    let mut per_action: BTreeMap<Action, usize> = BTreeMap::new();
    let mut commits = Vec::new();
    let mut total = 0;
    for s in &shards {
        for e in &s.events {
            *per_action.entry(e.action).or_default() += 1;
            total += 1;
        }
        commits.extend(s.commits.iter());
    }
    writeln!(out, "events: {total} in {} commits", commits.len())?;
    for (action, n) in &per_action {
        writeln!(out, "  {:<8} {n}", format!("{action:?}").to_lowercase())?;
    }
    commits.sort_by(|a, b| (b.events, &a.sha).cmp(&(a.events, &b.sha)));
    writeln!(out, "largest commits:")?;
    for c in commits.iter().take(10) {
        writeln!(
            out,
            "  {} {:>6}  {}",
            &c.sha[..12.min(c.sha.len())],
            c.events,
            c.subject
        )?;
    }
    writeln!(out, "shards: {} files, {bytes} bytes", files.len())?;
    Ok(())
}
