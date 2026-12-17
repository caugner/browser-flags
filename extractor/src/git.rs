//! Thin wrappers around the `git` CLI (plumbing only).

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use anyhow::{Context, Result, bail};

pub struct Git {
    pub repo: PathBuf,
}

/// Git-level commit data; the stored form is `model::CommitRecord`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
    pub sha: String,
    pub parents: Vec<String>,
    /// Committer time, unix seconds (UTC).
    pub time: i64,
    pub subject: String,
    pub body: String,
}

fn command(repo: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(repo)
        .args(["-c", "core.quotePath=false"])
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

impl Git {
    pub fn new(repo: impl Into<PathBuf>) -> Self {
        Git { repo: repo.into() }
    }

    fn run<I, S>(&self, args: I) -> Result<Vec<u8>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<S> = args.into_iter().collect();
        let out = command(&self.repo)
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .context("failed to run git")?;
        if !out.status.success() {
            bail!(
                "git {} failed: {}",
                args.iter()
                    .map(|a| a.as_ref().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(out.stdout)
    }

    fn run_text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.run(args)?).trim().to_string())
    }

    /// Resolves a revision to a full commit sha.
    pub fn resolve(&self, rev: &str) -> Result<String> {
        self.run_text(&[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{rev}^{{commit}}"),
        ])
    }

    pub fn commit_exists(&self, sha: &str) -> bool {
        command(&self.repo)
            .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// `--no-merges --topo-order --reverse`; the range is `<a>..<b>` or a single revision.
    pub fn rev_list(&self, range: &str, paths: &[&str]) -> Result<Vec<String>> {
        let mut args = vec![
            "rev-list",
            "--no-merges",
            "--topo-order",
            "--reverse",
            range,
            "--",
        ];
        args.extend_from_slice(paths);
        let out = self.run(&args)?;
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .map(str::to_string)
            .collect())
    }

    /// Position of each `wanted` commit in the `--topo-order --reverse` history of `rev`. Not
    /// path-limited, so it needs only the commit graph and works in a treeless clone.
    pub fn topo_index(&self, rev: &str, wanted: &HashSet<&str>) -> Result<HashMap<String, usize>> {
        let out = self.run(["rev-list", "--topo-order", "--reverse", rev])?;
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .enumerate()
            .filter(|(_, sha)| wanted.contains(sha))
            .map(|(i, sha)| (sha.to_string(), i))
            .collect())
    }

    /// `diff-tree --stdin`: commit sha to touched paths (commits touching none are absent).
    pub fn touched(
        &self,
        commits: &[String],
        paths: &[&str],
    ) -> Result<HashMap<String, Vec<String>>> {
        let mut result: HashMap<String, Vec<String>> = HashMap::new();
        if commits.is_empty() {
            return Ok(result);
        }
        let mut child = command(&self.repo)
            .args([
                "diff-tree",
                "--stdin",
                "-r",
                "--root",
                "--no-renames",
                "--name-only",
                "-z",
                "--",
            ])
            .args(paths)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("failed to run git diff-tree")?;
        let mut stdin = child.stdin.take().unwrap();
        let input: String = commits.iter().map(|c| format!("{c}\n")).collect();
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let mut out = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut out)?;
        writer.join().expect("writer thread panicked")?;
        if !child.wait()?.success() {
            bail!("git diff-tree failed");
        }
        let known: HashSet<&str> = commits.iter().map(String::as_str).collect();
        let mut current: Option<&str> = None;
        for token in out.split(|b| *b == 0).filter(|t| !t.is_empty()) {
            let token = String::from_utf8_lossy(token);
            let token = token.trim_end_matches('\n');
            if let Some(sha) = known.get(token) {
                current = Some(sha);
            } else if let Some(sha) = current {
                result
                    .entry(sha.to_string())
                    .or_default()
                    .push(token.to_string());
            }
        }
        Ok(result)
    }

    /// True when `a` is `b` or one of its ancestors.
    pub fn is_ancestor(&self, a: &str, b: &str) -> Result<bool> {
        let status = command(&self.repo)
            .args(["merge-base", "--is-ancestor", a, b])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("failed to run git merge-base")?;
        match status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => bail!("git merge-base --is-ancestor {a} {b} failed"),
        }
    }

    pub fn shallow_commits(&self) -> Result<HashSet<String>> {
        let dir = self.run_text(&["rev-parse", "--git-dir"])?;
        let file = self.repo.join(dir).join("shallow");
        match std::fs::read_to_string(&file) {
            Ok(text) => Ok(text.lines().map(|l| l.trim().to_string()).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashSet::new()),
            Err(e) => Err(e).with_context(|| format!("reading {}", file.display())),
        }
    }

    pub fn commit_reader(&self) -> Result<CommitReader> {
        Ok(CommitReader(Batch::spawn(&self.repo, "--batch")?))
    }

    pub fn path_resolver(&self) -> Result<PathResolver> {
        Ok(PathResolver(Batch::spawn(&self.repo, "--batch-check")?))
    }

    pub fn blob_reader(&self) -> Result<BlobReader> {
        Ok(BlobReader(Batch::spawn(&self.repo, "--batch")?))
    }

    /// Paths ever added or renamed-to, newest first, each with the commit that introduced it.
    pub fn added_paths(&self) -> Result<Vec<(String, String)>> {
        let out = self.run([
            "log",
            "--no-merges",
            "--diff-filter=AR",
            "--name-only",
            "--format=%x01%H",
            "-z",
        ])?;
        let text = String::from_utf8_lossy(&out);
        let mut result = Vec::new();
        let mut sha = String::new();
        for token in text.split('\0').filter(|t| !t.is_empty()) {
            if let Some(rest) = token.strip_prefix('\u{1}') {
                let (head, first_path) = rest.split_once('\n').unwrap_or((rest, ""));
                sha = head.to_string();
                if !first_path.is_empty() {
                    result.push((first_path.to_string(), sha.clone()));
                }
            } else {
                result.push((token.trim_start_matches('\n').to_string(), sha.clone()));
            }
        }
        Ok(result)
    }

    /// Tag names matching a `git tag -l` glob.
    pub fn tags(&self, pattern: &str) -> Result<Vec<String>> {
        Ok(self
            .run_text(&["tag", "-l", pattern])?
            .lines()
            .map(str::to_string)
            .collect())
    }

    pub fn merge_base(&self, a: &str, b: &str) -> Result<String> {
        self.run_text(&["merge-base", "--end-of-options", a, b])
    }

    /// `git log --format=<format> <extra> <rev>`, one line per commit, newest first.
    pub fn log_lines(&self, rev: &str, format: &str, extra: &[&str]) -> Result<Vec<String>> {
        let format = format!("--format={format}");
        let mut args = vec!["log", format.as_str()];
        args.extend_from_slice(extra);
        args.extend(["--end-of-options", rev]);
        Ok(self.run_text(&args)?.lines().map(str::to_string).collect())
    }

    pub fn grep(&self, rev: &str, pattern: &str, pathspec: &str) -> Result<Vec<String>> {
        let out = command(&self.repo)
            .args(["grep", "-n", "-E", pattern, rev, "--", pathspec])
            .stdin(Stdio::null())
            .output()?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect())
    }
}

/// A persistent `git cat-file` child process.
struct Batch {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Batch {
    fn spawn(repo: &Path, mode: &str) -> Result<Self> {
        let mut child = command(repo)
            .args(["cat-file", mode])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("failed to spawn git cat-file")?;
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::with_capacity(1 << 16, child.stdout.take().unwrap());
        Ok(Batch {
            child,
            stdin,
            stdout,
        })
    }

    fn line(&mut self, query: &str) -> Result<String> {
        writeln!(self.stdin, "{query}")?;
        self.stdin.flush()?;
        let mut line = String::new();
        if self.stdout.read_line(&mut line)? == 0 {
            bail!("git cat-file exited unexpectedly while reading {query}");
        }
        Ok(line.trim_end().to_string())
    }

    /// `--batch` object read: `None` when the object is missing.
    fn object(&mut self, query: &str) -> Result<Option<(String, Vec<u8>)>> {
        let header = self.line(query)?;
        let parts: Vec<&str> = header.split(' ').collect();
        if parts.len() != 3 {
            return Ok(None);
        }
        let size: usize = parts[2].parse().context("bad cat-file header")?;
        let mut data = vec![0u8; size + 1];
        self.stdout.read_exact(&mut data)?;
        data.pop();
        Ok(Some((parts[1].to_string(), data)))
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `cat-file --batch` on commit objects. The author line is never parsed.
pub struct CommitReader(Batch);

impl CommitReader {
    pub fn read(&mut self, sha: &str) -> Result<CommitInfo> {
        let (kind, data) = self
            .0
            .object(sha)?
            .with_context(|| format!("commit {sha} not found"))?;
        if kind != "commit" {
            bail!("{sha} is a {kind}, not a commit");
        }
        Ok(parse_commit(sha, &data))
    }
}

fn parse_commit(sha: &str, data: &[u8]) -> CommitInfo {
    let (head, message) = match data.windows(2).position(|w| w == b"\n\n") {
        Some(i) => (&data[..i], &data[i + 2..]),
        None => (data, &data[data.len()..]),
    };
    let mut parents = Vec::new();
    let mut time = 0;
    for line in head.split(|b| *b == b'\n') {
        if let Some(rest) = line.strip_prefix(b"parent ") {
            parents.push(String::from_utf8_lossy(rest).trim().to_string());
        } else if let Some(rest) = line.strip_prefix(b"committer ") {
            // `Name <email> <unix> <tz>`: only the trailing numbers are read.
            let text = String::from_utf8_lossy(rest);
            let mut fields = text.rsplit(' ');
            fields.next();
            time = fields.next().and_then(|t| t.parse().ok()).unwrap_or(0);
        }
    }
    let message = String::from_utf8_lossy(message);
    let (subject, body) = message.split_once('\n').unwrap_or((&message, ""));
    CommitInfo {
        sha: sha.to_string(),
        parents,
        time,
        subject: subject.trim_end().to_string(),
        body: body.to_string(),
    }
}

/// `cat-file --batch-check` for `<rev>:<path>`, yielding a blob id or `None` if missing.
pub struct PathResolver(Batch);

impl PathResolver {
    pub fn resolve(&mut self, rev: &str, path: &str) -> Result<Option<String>> {
        let line = self.0.line(&format!("{rev}:{path}"))?;
        let parts: Vec<&str> = line.split(' ').collect();
        Ok(match parts.as_slice() {
            [oid, "blob", _] => Some((*oid).to_string()),
            _ => None,
        })
    }
}

/// `cat-file --batch` for blobs, decoded with `String::from_utf8_lossy`.
pub struct BlobReader(Batch);

impl BlobReader {
    pub fn read(&mut self, oid: &str) -> Result<String> {
        let (_, data) = self
            .0
            .object(oid)?
            .with_context(|| format!("blob {oid} not found"))?;
        Ok(String::from_utf8_lossy(&data).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_commit_reads_parents_time_and_message_only() {
        let data = b"tree 1837e2a3fa5de2c1cce7c0117b8cfffd2bd263b7\nparent aaaa\nparent bbbb\nauthor A <a@example.invalid> 1 +0000\ncommitter C <c@example.invalid> 1522017580 +1100\ngpgsig -----BEGIN\n sig\n -----END\n\nBug 1 - subject  \n\nbody line\nDifferential Revision: x\n";
        let info = parse_commit("sha", data);
        assert_eq!(info.parents, vec!["aaaa", "bbbb"]);
        assert_eq!(info.time, 1_522_017_580);
        assert_eq!(info.subject, "Bug 1 - subject");
        assert_eq!(info.body, "\nbody line\nDifferential Revision: x\n");
        assert!(!format!("{info:?}").contains("example.invalid"));
    }

    #[test]
    fn parse_commit_without_message() {
        let info = parse_commit("sha", b"tree abc\ncommitter C <c> 5 +0000\n");
        assert_eq!((info.time, info.subject.as_str()), (5, ""));
    }
}
