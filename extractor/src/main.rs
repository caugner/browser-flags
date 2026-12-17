use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

use browser_flags::git::Git;
use browser_flags::model::Format;
use browser_flags::pipeline::{self, UpdateError, UpdateOptions};
use browser_flags::{browsers, discover, milestones, parse, stats, store, validate};

#[derive(Parser)]
#[command(name = "browser-flags", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Extract new events from a git checkout into the data directory.
    Update {
        #[arg(long, default_value = "firefox")]
        browser: String,
        #[arg(long)]
        repo: PathBuf,
        /// Full-history clone (may be treeless) for the replay order, when `--repo` is shallow.
        #[arg(long)]
        graph_repo: Option<PathBuf>,
        #[arg(long, default_value = "data")]
        data: PathBuf,
        #[arg(long = "ref", default_value = "origin/main")]
        git_ref: String,
        /// Ignore the stored state and rebuild from the start of history.
        #[arg(long)]
        full: bool,
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Check schemas, invariants and the replay-vs-HEAD mismatch count.
    Validate {
        #[arg(long, default_value = "data")]
        data: PathBuf,
        #[arg(long)]
        repo: Option<PathBuf>,
    },
    /// Print counts of flags and events.
    Stats {
        #[arg(long, default_value = "data")]
        data: PathBuf,
    },
    /// Parse one file and print the ParsedFile JSON.
    Parse {
        #[arg(long)]
        format: Format,
        file: PathBuf,
    },
    /// Print the events of one commit without writing anything.
    ShowCommit {
        #[arg(long, default_value = "firefox")]
        browser: String,
        #[arg(long)]
        repo: PathBuf,
        sha: String,
    },
    /// Write `milestones.json` from the release tags and the `chromium-releases` log.
    Milestones {
        #[arg(long, default_value = "chromium")]
        browser: String,
        /// Clone with the release tags and full commit graph (may be treeless).
        #[arg(long)]
        repo: PathBuf,
        #[arg(long = "ref", default_value = "origin/main")]
        git_ref: String,
        /// Clone of `chromium-releases`.
        #[arg(long)]
        releases: PathBuf,
        #[arg(long, default_value = "origin/releases")]
        releases_ref: String,
        #[arg(long, default_value = "data")]
        data: PathBuf,
    },
    /// Print every path the extractor reads for a browser, one per line (for blob prefetching).
    Paths {
        #[arg(long, default_value = "firefox")]
        browser: String,
    },
    /// List candidate pref files that are not in the registry.
    Discover {
        #[arg(long, default_value = "firefox")]
        browser: String,
        #[arg(long)]
        repo: PathBuf,
    },
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Update {
            browser,
            repo,
            graph_repo,
            data,
            git_ref,
            full,
            jobs,
        } => {
            pipeline::update(&UpdateOptions {
                browser,
                repo,
                graph_repo,
                data,
                git_ref,
                full,
                jobs,
            })?;
            Ok(())
        }
        Command::Validate { data, repo } => {
            let report = validate::validate(&data, repo.as_deref(), parse::parse)?;
            println!("{} files checked", report.files_checked);
            if report.email_like_values > 0 {
                println!(
                    "{} email-like strings outside commit subjects (pref values, not a violation)",
                    report.email_like_values
                );
            }
            if let Some(n) = report.replay_mismatches {
                println!(
                    "replay check: {n} (source, flag) pairs differ from the definitions at HEAD"
                );
                for example in &report.replay_examples {
                    println!("  {example}");
                }
            }
            if report.violations.is_empty() {
                println!("ok");
                return Ok(());
            }
            for v in &report.violations {
                eprintln!("violation: {v}");
            }
            bail!("{} violations", report.violations.len())
        }
        Command::Stats { data } => {
            print!("{}", stats::stats(&data)?);
            Ok(())
        }
        Command::Parse { format, file } => {
            let text = String::from_utf8_lossy(&std::fs::read(&file)?).into_owned();
            let out = parse::parse(format, &text);
            for w in &out.warnings {
                eprintln!("warning: {w}");
            }
            println!("{}", serde_json::to_string_pretty(&out.prefs)?);
            Ok(())
        }
        Command::ShowCommit { browser, repo, sha } => {
            let (commit, events) = pipeline::show_commit(&repo, &browser, &sha, parse::parse)?;
            let out = serde_json::json!({ "commit": commit, "events": events });
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(())
        }
        Command::Milestones {
            browser,
            repo,
            git_ref,
            releases,
            releases_ref,
            data,
        } => {
            if browser != "chromium" {
                bail!("milestones are only defined for chromium");
            }
            let table = milestones::compute(
                &Git::new(repo),
                &git_ref,
                &Git::new(releases),
                &releases_ref,
            )?;
            let written = store::write_milestones(&data, &table)?;
            eprintln!(
                "{} milestones, trunk {}{}",
                table.milestones.len(),
                table.trunk().map_or("?".into(), |n| n.to_string()),
                if written { "" } else { " (unchanged)" }
            );
            Ok(())
        }
        Command::Paths { browser } => {
            let spec =
                browsers::get(&browser).with_context(|| format!("unknown browser `{browser}`"))?;
            let docs = spec
                .docs
                .iter()
                .flat_map(|d| d.paths.iter().map(String::as_str));
            let version = match &spec.version {
                browsers::VersionRule::FileText(path) => Some(path.as_str()),
                browsers::VersionRule::Milestones => None,
            };
            for path in spec.all_paths().into_iter().chain(docs).chain(version) {
                println!("{path}");
            }
            Ok(())
        }
        Command::Discover { browser, repo } => {
            let (found, moz_build) = discover::discover(&repo, &browser)?;
            for c in found {
                println!("{}\t{}\t{}", c.path, c.pref_lines, c.commit);
            }
            for line in moz_build {
                println!("moz.build\t{line}");
            }
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            let code = err
                .downcast_ref::<UpdateError>()
                .map_or(1, UpdateError::exit_code);
            ExitCode::from(code)
        }
    }
}
