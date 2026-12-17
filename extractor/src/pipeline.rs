use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use lru::LruCache;
use rayon::prelude::*;

use crate::browsers::{self, BrowserSpec, VersionRule};
use crate::commit_meta;
use crate::diff::{self, SourceDiff};
use crate::git::{CommitInfo, Git, PathResolver};
use crate::model::{CommitRecord, Event, Format, ParseOutput, ParsedFile, Shard, Variant};
use crate::parse;
use crate::store;
use crate::week;

/// Signature of `parse::parse`, injectable for tests.
pub type ParseFn = fn(Format, &str) -> ParseOutput;

#[derive(Clone, Debug)]
pub struct UpdateOptions {
    pub browser: String,
    pub repo: PathBuf,
    /// Clone with the full commit graph (it may be treeless) for the replay order of
    /// `flags.json`, when `repo` is shallow; defaults to `repo`.
    pub graph_repo: Option<PathBuf>,
    pub data: PathBuf,
    pub git_ref: String,
    pub full: bool,
    pub jobs: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateSummary {
    pub commits: usize,
    pub events: usize,
    pub shards_written: usize,
}

/// Failures with a dedicated process exit code.
#[derive(Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// Exit code 3: the state commit is missing or not an ancestor of the ref.
    StateCommitMissing(String),
    /// Exit code 4: a commit in range (or its parent) is a shallow boundary.
    ShallowBoundary(String),
}

impl UpdateError {
    pub fn exit_code(&self) -> u8 {
        match self {
            UpdateError::StateCommitMissing(_) => 3,
            UpdateError::ShallowBoundary(_) => 4,
        }
    }
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpdateError::StateCommitMissing(sha) => {
                write!(
                    f,
                    "state commit {sha} is missing or not an ancestor of the ref"
                )
            }
            UpdateError::ShallowBoundary(sha) => {
                write!(
                    f,
                    "commit {sha} is at the shallow boundary, deepen the clone"
                )
            }
        }
    }
}

impl std::error::Error for UpdateError {}

/// Definitions by flag, then by source id.
pub type Definitions = BTreeMap<String, BTreeMap<String, Vec<Variant>>>;
/// Comments by flag, then by source id.
pub type Docs = BTreeMap<String, BTreeMap<String, String>>;
/// Definition lines by flag, then by source id (index for index with `Definitions`).
pub type Lines = BTreeMap<String, BTreeMap<String, Vec<u32>>>;

/// What the sources define at one commit.
#[derive(Clone, Debug, Default)]
pub struct Heads {
    pub defs: Definitions,
    pub docs: Docs,
    pub lines: Lines,
}

/// The events of one commit, with what is needed to store its record.
#[derive(Clone, Debug)]
pub struct CommitResult {
    pub info: CommitInfo,
    pub version: Option<String>,
    pub events: Vec<Event>,
}

/// The blob that represents a source at one revision.
#[derive(Clone, Debug)]
struct Effective {
    oid: String,
    path: String,
}

/// One source diff to compute: (commit index, before, after).
type DiffJob<'a> = (usize, &'a Option<Effective>, &'a Option<Effective>);

struct Prepared {
    info: CommitInfo,
    version: Option<String>,
    /// Per touched source index: (before, after).
    touched: Vec<(usize, Option<Effective>, Option<Effective>)>,
}

struct Progress {
    start: Instant,
    label: &'static str,
    total: usize,
    done: AtomicUsize,
}

impl Progress {
    fn new(start: Instant, label: &'static str, total: usize) -> Self {
        Progress {
            start,
            label,
            total,
            done: AtomicUsize::new(0),
        }
    }

    fn tick(&self) {
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        let step = (self.total / 20).max(500);
        if done.is_multiple_of(step) && done != self.total {
            self.report(done);
        }
    }

    fn report(&self, done: usize) {
        eprintln!(
            "[{:>7.1}s] {}: {done}/{}",
            self.start.elapsed().as_secs_f64(),
            self.label,
            self.total
        );
    }

    fn finish(&self) {
        self.report(self.total);
    }
}

fn effective(
    resolver: &mut PathResolver,
    spec: &browsers::SourceSpec,
    rev: &str,
) -> Result<Option<Effective>> {
    for path in &spec.paths {
        if let Some(oid) = resolver.resolve(rev, path)? {
            return Ok(Some(Effective {
                oid,
                path: path.clone(),
            }));
        }
    }
    Ok(None)
}

fn pool(jobs: Option<usize>) -> Result<rayon::ThreadPool> {
    let mut builder = rayon::ThreadPoolBuilder::new();
    if let Some(n) = jobs {
        builder = builder.num_threads(n.max(1));
    }
    Ok(builder.build()?)
}

/// Pure function of (parent tree, commit tree) per commit: events for each of `commits`.
pub fn extract(
    git: &Git,
    spec: &BrowserSpec,
    commits: &[String],
    parse_fn: ParseFn,
    guard_shallow: bool,
    start: Instant,
) -> Result<Vec<CommitResult>> {
    let paths = spec.all_paths();
    let touched = git.touched(commits, &paths)?;
    let shallow = if guard_shallow {
        git.shallow_commits()?
    } else {
        HashSet::new()
    };

    let threads = rayon::current_num_threads();
    let chunk = (commits.len() / (threads * 4)).max(256);
    let progress = Progress::new(start, "commits resolved", commits.len());
    let chunks: Vec<Vec<Prepared>> = commits
        .par_chunks(chunk)
        .map(|shas| -> Result<Vec<Prepared>> {
            let mut reader = git.commit_reader()?;
            let mut resolver = git.path_resolver()?;
            let mut blobs = git.blob_reader()?;
            let mut versions: HashMap<String, Option<String>> = HashMap::new();
            let mut out = Vec::with_capacity(shas.len());
            for sha in shas {
                progress.tick();
                let info = reader.read(sha)?;
                if shallow.contains(sha) || info.parents.iter().any(|p| shallow.contains(p)) {
                    return Err(UpdateError::ShallowBoundary(sha.clone()).into());
                }
                let parent = info.parents.first();
                let paths_touched = touched.get(sha).map(Vec::as_slice).unwrap_or_default();
                let mut per_source = Vec::new();
                for (i, source) in spec.sources.iter().enumerate() {
                    if !source.paths.iter().any(|p| paths_touched.contains(p)) {
                        continue;
                    }
                    let after = effective(&mut resolver, source, sha)?;
                    let before = match parent {
                        Some(p) => effective(&mut resolver, source, p)?,
                        None => None,
                    };
                    per_source.push((i, before, after));
                }
                let version = match &spec.version {
                    VersionRule::FileText(path) => match resolver.resolve(sha, path)? {
                        Some(oid) => match versions.get(&oid) {
                            Some(v) => v.clone(),
                            None => {
                                let text = blobs.read(&oid)?;
                                let v = Some(text.trim().to_string()).filter(|v| !v.is_empty());
                                versions.insert(oid, v.clone());
                                v
                            }
                        },
                        None => None,
                    },
                    VersionRule::Milestones => None,
                };
                out.push(Prepared {
                    info,
                    version,
                    touched: per_source,
                });
            }
            Ok(out)
        })
        .collect::<Result<_>>()?;
    progress.finish();
    let prepared: Vec<Prepared> = chunks.into_iter().flatten().collect();

    let warnings = AtomicUsize::new(0);
    // Per source, the (commit index, before, after) whose blobs differ, in commit order.
    let mut per_source_jobs: Vec<Vec<DiffJob>> = vec![Vec::new(); spec.sources.len()];
    for (ci, p) in prepared.iter().enumerate() {
        for (si, b, a) in &p.touched {
            if b.as_ref().map(|e| &e.oid) != a.as_ref().map(|e| &e.oid) {
                per_source_jobs[*si].push((ci, b, a));
            }
        }
    }
    let work: usize = per_source_jobs.iter().map(Vec::len).sum();
    // Contiguous chunks keep consecutive revisions (and their cached parses) together; each
    // chunk boundary costs at most one extra parse.
    let chunk = (work / (threads * 4)).max(128);
    let units: Vec<(usize, &[DiffJob])> = per_source_jobs
        .iter()
        .enumerate()
        .flat_map(|(si, jobs)| jobs.chunks(chunk).map(move |c| (si, c)))
        .collect();
    let progress = Progress::new(start, "source diffs", work);
    let per_unit: Vec<Vec<(usize, SourceDiff)>> = units
        .par_iter()
        .map(|&(si, jobs)| -> Result<Vec<(usize, SourceDiff)>> {
            let source = &spec.sources[si];
            let mut reader = git.blob_reader()?;
            let mut cache: LruCache<(String, Format), Arc<ParsedFile>> =
                LruCache::new(NonZeroUsize::new(16).unwrap());
            let mut load = |eff: &Option<Effective>| -> Result<Arc<ParsedFile>> {
                let Some(eff) = eff else {
                    return Ok(Arc::new(ParsedFile::new()));
                };
                let format = source.format_for_path(&eff.path);
                let key = (eff.oid.clone(), format);
                if let Some(hit) = cache.get(&key) {
                    return Ok(hit.clone());
                }
                let text = reader.read(&eff.oid)?;
                let out = parse_fn(format, &text);
                warnings.fetch_add(out.warnings.len(), Ordering::Relaxed);
                let parsed = Arc::new(out.prefs);
                cache.put(key, parsed.clone());
                Ok(parsed)
            };
            let mut diffs = Vec::new();
            for &(ci, before, after) in jobs {
                progress.tick();
                let b = load(before)?;
                let a = load(after)?;
                let d = diff::diff_source(&source.id, source.format.meta_rule(), &b, &a);
                if !d.is_empty() {
                    diffs.push((ci, d));
                }
            }
            Ok(diffs)
        })
        .collect::<Result<_>>()?;
    progress.finish();
    let warned = warnings.load(Ordering::Relaxed);
    if warned > 0 {
        eprintln!("parser warnings: {warned}");
    }

    let mut by_commit: Vec<Vec<SourceDiff>> = vec![Vec::new(); prepared.len()];
    for (ci, d) in per_unit.into_iter().flatten() {
        by_commit[ci].push(d);
    }
    let rules = spec.source_rules();
    Ok(prepared
        .into_iter()
        .zip(by_commit)
        .map(|(p, diffs)| CommitResult {
            events: diff::combine(&p.info.sha, diffs, &rules),
            info: p.info,
            version: p.version,
        })
        .collect())
}

/// Definitions at `rev`: a fresh parse of each source's effective blob.
pub fn definitions_at(
    git: &Git,
    spec: &BrowserSpec,
    rev: &str,
    parse_fn: ParseFn,
) -> Result<Definitions> {
    Ok(read_heads(git, spec, rev, parse_fn)?.defs)
}

/// Definitions, comments and definition lines at `rev`. Only this path pays for lines.
pub fn heads_at(git: &Git, spec: &BrowserSpec, rev: &str) -> Result<Heads> {
    read_heads(git, spec, rev, parse::parse_with_lines)
}

fn read_heads(git: &Git, spec: &BrowserSpec, rev: &str, parse_fn: ParseFn) -> Result<Heads> {
    let parsed: Vec<(String, ParseOutput)> = spec
        .sources
        .par_iter()
        .map(|source| -> Result<(String, ParseOutput)> {
            let mut resolver = git.path_resolver()?;
            let Some(eff) = effective(&mut resolver, source, rev)? else {
                return Ok((source.id.clone(), ParseOutput::default()));
            };
            let text = git.blob_reader()?.read(&eff.oid)?;
            let mut out = parse_fn(source.format_for_path(&eff.path), &text);
            // The dashboard links `paths[0]`, so lines of a fallback path would point nowhere.
            if !out.lines.is_empty() && source.paths.first() != Some(&eff.path) {
                eprintln!(
                    "warning: {} is read from `{}`, not `{}`: no definition lines",
                    source.id, eff.path, source.paths[0]
                );
                out.lines.clear();
            }
            Ok((source.id.clone(), out))
        })
        .collect::<Result<_>>()?;
    let mut heads = Heads::default();
    for (source, out) in &parsed {
        if !out.doc_refs.is_empty()
            && let Some(doc_spec) = spec.docs.iter().find(|d| &d.source == source)
        {
            for (flag, doc) in resolve_docs(git, doc_spec, rev, &out.doc_refs)? {
                heads
                    .docs
                    .entry(flag)
                    .or_default()
                    .insert(source.clone(), doc);
            }
        }
    }
    for (source, out) in parsed {
        for (flag, variants) in out.prefs {
            heads
                .defs
                .entry(flag)
                .or_default()
                .insert(source.clone(), variants);
        }
        for (flag, doc) in out.docs {
            heads
                .docs
                .entry(flag)
                .or_default()
                .insert(source.clone(), doc);
        }
        for (flag, lines) in out.lines {
            heads
                .lines
                .entry(flag)
                .or_default()
                .insert(source.clone(), lines);
        }
    }
    Ok(heads)
}

/// Docs as "Name\n\nDescription" from the symbols in `doc_refs`, looked up in the companion files
/// at `rev`. A flag whose name symbol does not resolve gets no doc.
fn resolve_docs(
    git: &Git,
    doc_spec: &browsers::DocSpec,
    rev: &str,
    doc_refs: &BTreeMap<String, (String, String)>,
) -> Result<BTreeMap<String, String>> {
    let mut resolver = git.path_resolver()?;
    let mut blobs = git.blob_reader()?;
    let mut texts: HashMap<String, String> = HashMap::new();
    for path in &doc_spec.paths {
        if let Some(oid) = resolver.resolve(rev, path)? {
            for (symbol, text) in parse::flag_descriptions::parse(&blobs.read(&oid)?) {
                texts.entry(symbol).or_insert(text);
            }
        }
    }
    let mut docs = BTreeMap::new();
    let mut unresolved = 0;
    for (flag, (name, description)) in doc_refs {
        let Some(name) = texts.get(name) else {
            unresolved += 1;
            continue;
        };
        let doc = match texts.get(description) {
            Some(description) if !description.is_empty() => format!("{name}\n\n{description}"),
            _ => name.clone(),
        };
        docs.insert(flag.clone(), doc);
    }
    if unresolved > 0 {
        eprintln!(
            "warning: {unresolved} of {} {} docs have no text in {}",
            doc_refs.len(),
            doc_spec.source,
            doc_spec.paths.join(", ")
        );
    }
    Ok(docs)
}

/// Trimmed text of the file at `path` in `rev`, or empty when it does not exist.
fn file_text_at(git: &Git, rev: &str, path: &str) -> Result<String> {
    Ok(match git.path_resolver()?.resolve(rev, path)? {
        Some(oid) => git.blob_reader()?.read(&oid)?.trim().to_string(),
        None => String::new(),
    })
}

/// Topological positions of the commits in `shards`, warning when the clone misses some of them
/// (a shallow clone without `--graph-repo`), as `flags.json` then depends on the clone depth.
pub fn replay_positions(
    graph: &Git,
    head: &str,
    shards: &[Shard],
) -> Result<HashMap<String, usize>> {
    let wanted: HashSet<&str> = shards
        .iter()
        .flat_map(|s| s.commits.iter().map(|c| c.sha.as_str()))
        .collect();
    let positions = graph.topo_index(head, &wanted)?;
    let missing = wanted.len() - positions.len();
    if missing > 0 {
        eprintln!(
            "warning: {missing} of {} commits are not in the history of {head} in {}; pass --graph-repo with a full-history clone",
            wanted.len(),
            graph.repo.display()
        );
    }
    Ok(positions)
}

pub fn update(opts: &UpdateOptions) -> Result<UpdateSummary> {
    update_with(opts, parse::parse)
}

pub fn update_with(opts: &UpdateOptions, parse_fn: ParseFn) -> Result<UpdateSummary> {
    pool(opts.jobs)?.install(|| run_update(opts, parse_fn))
}

fn run_update(opts: &UpdateOptions, parse_fn: ParseFn) -> Result<UpdateSummary> {
    let start = Instant::now();
    let spec = browsers::get(&opts.browser)
        .with_context(|| format!("unknown browser `{}`", opts.browser))?;
    let git = Git::new(&opts.repo);
    let head = git
        .resolve(&opts.git_ref)
        .with_context(|| format!("cannot resolve ref `{}`", opts.git_ref))?;
    let data = &opts.data;

    let state = if opts.full {
        None
    } else {
        store::read_meta(data, &spec.id)?
    };
    // `None` when already up to date: no commits to extract, but the files derived from the
    // head revision are still rebuilt, so extractor changes reach them without a new commit.
    let range = match &state {
        Some(meta) if meta.last_commit == head => None,
        Some(meta) => {
            let last = &meta.last_commit;
            if !git.commit_exists(last) || !git.is_ancestor(last, &head)? {
                return Err(UpdateError::StateCommitMissing(last.clone()).into());
            }
            Some(format!("{last}..{head}"))
        }
        None => Some(head.clone()),
    };

    let commits = match &range {
        Some(range) => {
            let commits = git.rev_list(range, &spec.all_paths())?;
            eprintln!(
                "[{:>7.1}s] {} commits in {range}",
                start.elapsed().as_secs_f64(),
                commits.len()
            );
            commits
        }
        None => {
            eprintln!("up to date at {head}, rebuilding derived files");
            Vec::new()
        }
    };
    let results = extract(&git, &spec, &commits, parse_fn, true, start)?;

    let mut weeks: BTreeMap<String, (Vec<CommitRecord>, Vec<Event>)> = BTreeMap::new();
    let mut event_count = 0;
    for r in results.into_iter().filter(|r| !r.events.is_empty()) {
        event_count += r.events.len();
        let entry = weeks.entry(week::iso_week(r.info.time)).or_default();
        entry.0.push(commit_meta::record(
            spec.commits,
            &r.info,
            r.version,
            r.events.len() as u32,
        ));
        entry.1.extend(r.events);
    }

    let mut shards_written = 0;
    let mut produced = HashSet::new();
    for (week, (commits, events)) in weeks {
        let existing = if opts.full {
            None
        } else {
            store::read_shard(&store::shard_path(data, &spec.id, &week))?
        };
        let shard = store::merge_shard(existing, &spec.id, &week, commits, events);
        produced.insert(store::shard_path(data, &spec.id, &week));
        if store::write_shard(data, &shard)? {
            shards_written += 1;
        }
    }
    if opts.full {
        let removed = store::remove_stale_shards(data, &spec.id, &produced)?;
        if removed > 0 {
            eprintln!("removed {removed} stale shard files");
        }
    }

    let heads = heads_at(&git, &spec, &head)?;
    let shards = store::read_shards(data, &spec.id)?;
    let graph_git = opts.graph_repo.as_deref().map(Git::new);
    let positions = replay_positions(graph_git.as_ref().unwrap_or(&git), &head, &shards)?;
    let mut flags = store::build_flags(
        &spec.id,
        &head,
        &shards,
        &heads,
        &positions,
        &spec.source_ids(),
    )?;
    let version = match &spec.version {
        VersionRule::FileText(path) => file_text_at(&git, &head, path)?,
        VersionRule::Milestones => match store::read_milestones(data, &spec.id)? {
            Some(table) => {
                table.label(&mut flags, &shards);
                table.trunk().map(|n| n.to_string()).unwrap_or_default()
            }
            None => {
                eprintln!("warning: no milestones.json, so versions stay empty (run `milestones`)");
                String::new()
            }
        },
    };
    store::write_flags(data, &flags)?;
    store::write_sources(data, &spec.id, &spec.sources_file())?;

    let head_info = git.commit_reader()?.read(&head)?;
    let meta = spec.meta(&head, &week::iso_datetime(head_info.time), &version);
    store::write_meta(data, &meta)?;

    eprintln!(
        "[{:>7.1}s] done: {} commits, {} events, {} shards written, {} flags",
        start.elapsed().as_secs_f64(),
        commits.len(),
        event_count,
        shards_written,
        flags.flags.len()
    );
    Ok(UpdateSummary {
        commits: commits.len(),
        events: event_count,
        shards_written,
    })
}

/// Events of a single commit, nothing written.
pub fn show_commit(
    repo: &std::path::Path,
    browser: &str,
    rev: &str,
    parse_fn: ParseFn,
) -> Result<(CommitRecord, Vec<Event>)> {
    let spec = browsers::get(browser).with_context(|| format!("unknown browser `{browser}`"))?;
    let git = Git::new(repo);
    let sha = git.resolve(rev)?;
    let info = git.commit_reader()?.read(&sha)?;
    if info.parents.len() > 1 {
        bail!("{sha} is a merge commit, which is never diffed");
    }
    let mut results = pool(None)?.install(|| {
        extract(
            &git,
            &spec,
            std::slice::from_ref(&sha),
            parse_fn,
            false,
            Instant::now(),
        )
    })?;
    let r = results.pop().context("no result for commit")?;
    let record = commit_meta::record(spec.commits, &r.info, r.version, r.events.len() as u32);
    Ok((record, r.events))
}
