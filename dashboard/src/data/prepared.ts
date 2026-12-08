import type { ValueType } from "../lib/values.ts";
import type { Commit, FlagEvent, Meta, Ref, SourceSpec, Variant, WeekLabel } from "./contract.ts";

/** Types of the files written by `scripts/prepare-data.ts` into `public/data/`. */

export interface BrowserIndex {
  id: string;
  meta: Meta;
  sources: SourceSpec[];
  /** Newest first. */
  weeks: { week: WeekLabel; commits: number; events: number }[];
}

/** `index.json` */
export interface IndexFile {
  schema: 1;
  browsers: BrowserIndex[];
}

/** `[date, version]` with an empty string when the version is unknown. */
export type CompactRef = [date: string, version: string];

export const FLAG_COLS = [
  "name",
  "status",
  "sources",
  "display",
  "first",
  "last",
  "removed",
  "bucket",
  "types",
  "doc",
] as const;

export type FlagRowTuple = [
  name: string,
  status: "active" | "removed",
  sources: string[],
  display: string,
  first: CompactRef | null,
  last: CompactRef | null,
  removed: CompactRef | null,
  bucket: string,
  types: ValueType[],
  doc: string,
];

/** `<browser>/flags.json`, columnar and sorted by name. */
export interface FlagsTableFile {
  schema: 1;
  browser: string;
  commit: string;
  cols: typeof FLAG_COLS;
  rows: FlagRowTuple[];
}

export interface FlagRow {
  name: string;
  status: "active" | "removed";
  sources: string[];
  display: string;
  first: CompactRef | null;
  last: CompactRef | null;
  removed: CompactRef | null;
  bucket: string;
  /** Value types across the current (or, once removed, last) definitions. */
  types: ValueType[];
  /** Descriptions of all sources, in source order; empty when there is none. */
  doc: string;
}

/** An event with its commit inlined; the flag is the key of the enclosing entry. */
export type HistoryEvent = Omit<FlagEvent, "commit" | "flag"> & { commit: Commit };

export interface HistoryEntry {
  defs: Record<string, Variant[]>;
  /** Comment above the pref, by source id; absent when none. */
  doc?: Record<string, string>;
  /** 1-based line of each variant in the source's first path, by source id; absent when unknown. */
  lines?: Record<string, number[]>;
  /** Chronological (oldest first). */
  events: HistoryEvent[];
}

/** `<browser>/history/<bb>.json` */
export type HistoryFile = Record<string, HistoryEntry>;

export type { Ref };
