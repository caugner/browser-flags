# browser-flags

A history of browser preferences (flags). The extractor walks the Firefox and Chromium git histories, parses the flag files of every commit, and records when each flag was added, removed, changed or moved. A static dashboard presents the changes by week, a searchable flag list, and the timeline of a single flag.

Chromium values are source defaults: in Chrome, Finch field trials, command-line switches and enterprise policies can override them.

## Layout

```
extractor/            Rust crate `browser-flags` (CLI + library)
schema/               JSON Schemas (2020-12), the contract between extractor and dashboard
fixtures/data/        hand-written mini dataset used by tests and the dashboard build
data/                 checkout of the `data` branch (generated dataset, not tracked on `main`)
dashboard/            Vite + Lit + TypeScript site
```

The generated dataset lives on the orphan `data` branch, whose root holds one directory per browser. Check it out next to the code with `git worktree add data data`.

Data format: `data/<browser>/{meta,sources,flags}.json` (plus `milestones.json` for Chromium) and weekly event shards in `data/<browser>/events/<isoYear>/<isoYear>-W<ww>.json`. See `schema/` for the exact shape.

## Extractor

Requires a local Firefox checkout (a blobless clone is enough for incremental runs).

```sh
cargo run --release -- update --browser firefox --repo ~/path/to/firefox --ref origin/main --data data
cargo run --release -- validate --data data
cargo run --release -- stats --data data
```

Add `--full` to rebuild from the start of history. With a shallow `--repo`, pass `--graph-repo` with a full-history clone (a treeless `--filter=tree:0` clone is enough, see `scripts/fetch-graph.sh`): `flags.json` replays events in topological order, which a shallow clone cannot provide. Exit codes: 0 ok, 2 usage, 3 state commit missing or not an ancestor, 4 shallow boundary hit.

For Chromium, first write `data/chromium/milestones.json`, which maps commit positions to milestones (from the `<milestone>.0.<build>.0` tags in `--repo` and the log of a `chromium-releases` clone), then run `update --browser chromium`:

```sh
cargo run --release -- milestones --repo ~/path/to/chromium --releases ~/path/to/chromium-releases --data data
cargo run --release -- update --browser chromium --repo ~/path/to/chromium --data data
```

Checks: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.

## Dashboard

```sh
cd dashboard
npm ci
npm run dev                          # uses ../data
DATA_DIR=../fixtures/data npm run dev  # uses the fixtures
npm run build
```

## Scheduled updates

A daily workflow (`update-data.yml`) extracts new commits of each browser in a parallel job (for Chromium, after refreshing `milestones.json`), pushes the result of the jobs that succeeded to the `data` branch in one commit, and redeploys the dashboard to GitHub Pages (Pages source must be set to "GitHub Actions"). GitHub disables scheduled workflows after 60 days without repository activity; re-enable the workflow manually if that happens.

## License

[MPL-2.0](LICENSE), for code and data. The data is derived from the Firefox source code.
