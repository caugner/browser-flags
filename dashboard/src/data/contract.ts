// Mirrors schema/*.schema.json. Keep in sync with schema/ and extractor/src/model.rs.

export type Format =
  | "prefs-js"
  | "static-yaml"
  | "static-h"
  | "lookandfeel-cpp"
  | "blink-json5"
  | "blink-in"
  | "about-flags-cc"
  | "flag-metadata-json"
  | "flag-list-json";
export type Tier = "core" | "legacy" | "extra";
export type Action = "added" | "removed" | "changed" | "moved";
export type Change = "condition" | "value" | "type" | "attrs" | "meta";
export type Kind =
  "pref" | "sticky_pref" | "lockPref" | "user_pref" | "localDefPref" | "config" | "defaultPref";

/** 40 hex characters. */
export type Sha = string;
/** `YYYY-MM-DDTHH:MM:SSZ`, UTC. */
export type IsoDateTime = string;
/** ISO week label such as `2023-W38`. */
export type WeekLabel = string;

/** `meta.json` */
export interface Meta {
  schema: 1;
  browser: string;
  label: string;
  repo: string;
  ref: string;
  last_commit: Sha;
  last_commit_date: IsoDateTime;
  version: string;
  urls: {
    /** Contains `{sha}`. */
    commit: string;
    /** Contains `{bug}`. */
    bug: string;
    /** Contains `{revision}`. */
    revision: string;
    /** Contains `{sha}` and `{path}`. */
    file: string;
  };
}

export interface SourceSpec {
  id: string;
  label: string;
  format: Format;
  tier: Tier;
  /** Priority order: the first path that exists is the effective file. */
  paths: string[];
}

/** `sources.json`, in registry order. */
export interface Sources {
  schema: 1;
  sources: SourceSpec[];
}

/** Absent keys mean the default (no condition, not locked, and so on). */
export interface Variant {
  when?: string;
  value: string;
  type: string;
  kind?: Kind;
  locked?: true;
  sticky?: true;
  mirror?: string;
  meta?: Record<string, string>;
}

export interface Ref {
  commit: Sha;
  date: IsoDateTime;
  version?: string;
}

export interface Flag {
  name: string;
  status: "active" | "removed";
  /** Keys of `defs`, in registry order. */
  sources: string[];
  /** For removed flags: the last known definitions. */
  defs: Record<string, Variant[]>;
  first: Ref | null;
  last: Ref | null;
  /** Non-null exactly when `status` is `removed`. */
  removed: Ref | null;
  events: number;
  /** Comment block above the pref, by source id. Active flags only; absent when none. */
  doc?: Record<string, string>;
  /**
   * 1-based line of each variant's definition in `paths[0]` at `commit`, by source id, index for
   * index with `defs[source]`. Active flags only; absent when none.
   */
  lines?: Record<string, number[]>;
}

/** `flags.json`, sorted by name. */
export interface FlagsFile {
  schema: 1;
  browser: string;
  commit: Sha;
  flags: Flag[];
}

/** `milestones.json` (Chromium), ascending. */
export interface MilestonesFile {
  schema: 1;
  browser: string;
  milestones: Milestone[];
}

export interface Milestone {
  milestone: number;
  /** Build of the `<milestone>.0.<build>.0` tag the branch starts from. */
  build: number;
  branch_point: Sha;
  /** Commits at or before this trunk position first ship in this milestone. */
  position: number;
  branch_date: IsoDateTime;
  /** `YYYY-MM-DD` of the first stable release. */
  stable_date?: string;
}

export interface Commit {
  sha: Sha;
  date: IsoDateTime;
  subject: string;
  bugs: number[];
  /** Phabricator revision such as `D188384`, or a Gerrit change number such as `3696276`. */
  revision?: string;
  version?: string;
  /** Chromium commit position. */
  position?: number;
  backout?: true;
  reverts?: Sha[];
  /** Number of events of this commit in the shard. */
  events: number;
}

export interface FlagEvent {
  commit: Sha;
  flag: string;
  source: string;
  action: Action;
  /** Only for `moved`. */
  from?: string;
  /** Absent for `added`. */
  before?: Variant[];
  /** Absent for `removed`. */
  after?: Variant[];
  /** Present for `changed` and `moved`; sorted in `Change` declaration order. */
  changes?: Change[];
}

/** `events/<isoYear>/<isoYear>-W<ww>.json`; commits sorted by (date, sha). */
export interface Shard {
  schema: 1;
  browser: string;
  week: WeekLabel;
  commits: Commit[];
  events: FlagEvent[];
}
