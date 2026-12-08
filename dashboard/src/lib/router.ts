import type { Action, Tier } from "../data/contract.ts";
import { VALUE_TYPES } from "./values.ts";
import type { ValueType } from "./values.ts";

export const WEEKS_PAGE = 8;
export const ACTIONS: readonly Action[] = ["added", "removed", "changed", "moved"];
export const TIERS: readonly Tier[] = ["core", "extra", "legacy"];

export type ChangeGrouping = "flag" | "bug";
export type ChangeSort = "date" | "name";

export interface ChangesParams {
  /** Number of newest weeks shown. */
  weeks: number;
  source: string[];
  tier: Tier[];
  action: Action[];
  type: ValueType[];
  /** True shows backouts and the commits they revert, which are hidden by default. */
  backouts: boolean;
  q: string;
  group: ChangeGrouping;
  /** `name` sorts by flag name prefix and name, or by bug number. */
  sort: ChangeSort;
}

export type FlagStatusFilter = "active" | "removed" | "all";
export type FlagSort = "name" | "last";

export interface FlagsParams {
  q: string;
  status: FlagStatusFilter;
  source: string[];
  tier: Tier[];
  type: ValueType[];
  sort: FlagSort;
}

export type Route =
  | { name: "home" }
  | { name: "changes"; browser: string; params: ChangesParams }
  | { name: "flags"; browser: string; params: FlagsParams }
  | { name: "flag"; browser: string; flag: string }
  | { name: "notfound"; hash: string };

export const defaultChangesParams = (): ChangesParams => ({
  weeks: WEEKS_PAGE,
  source: [],
  tier: [],
  action: [],
  type: [],
  backouts: false,
  q: "",
  group: "flag",
  sort: "name",
});

export const defaultFlagsParams = (): FlagsParams => ({
  q: "",
  status: "active",
  source: [],
  tier: [],
  type: [],
  sort: "name",
});

const list = (v: string | null): string[] => (v ? v.split(",").filter(Boolean) : []);
const pick = <T extends string>(values: string[], allowed: readonly T[]): T[] =>
  values.filter((v): v is T => (allowed as readonly string[]).includes(v));

function parseChanges(q: URLSearchParams): ChangesParams {
  const d = defaultChangesParams();
  const weeks = Number.parseInt(q.get("weeks") ?? "", 10);
  return {
    weeks: Number.isFinite(weeks) && weeks > 0 ? Math.min(weeks, 5000) : d.weeks,
    source: list(q.get("source")),
    tier: pick(list(q.get("tier")), TIERS),
    action: pick(list(q.get("action")), ACTIONS),
    type: pick(list(q.get("type")), VALUE_TYPES),
    backouts: q.get("backouts") === "1",
    q: q.get("q") ?? "",
    group: q.get("group") === "bug" ? "bug" : "flag",
    sort: q.get("sort") === "date" ? "date" : "name",
  };
}

function parseFlags(q: URLSearchParams): FlagsParams {
  const status = q.get("status");
  const sort = q.get("sort");
  return {
    q: q.get("q") ?? "",
    status: status === "removed" || status === "all" ? status : "active",
    source: list(q.get("source")),
    tier: pick(list(q.get("tier")), TIERS),
    type: pick(list(q.get("type")), VALUE_TYPES),
    sort: sort === "last" ? "last" : "name",
  };
}

export function parseHash(hash: string): Route {
  const raw = hash.replace(/^#/, "");
  const [path = "", query = ""] = raw.split("?", 2);
  const parts = path.split("/").filter(Boolean);
  if (parts.length === 0) return { name: "home" };
  try {
    const params = new URLSearchParams(query);
    const browser = decodeURIComponent(parts[0]!);
    const view = parts[1];
    if (parts.length === 1 || (parts.length === 2 && view === "changes")) {
      return { name: "changes", browser, params: parseChanges(params) };
    }
    if (parts.length === 2 && view === "flags") {
      return { name: "flags", browser, params: parseFlags(params) };
    }
    if (parts.length === 3 && view === "flag") {
      return { name: "flag", browser, flag: decodeURIComponent(parts[2]!) };
    }
  } catch {
    // Malformed percent-encoding falls through to notfound.
  }
  return { name: "notfound", hash };
}

function query(entries: [string, string | undefined][]): string {
  const p = new URLSearchParams();
  for (const [k, v] of entries) if (v) p.set(k, v);
  const s = p.toString().replace(/%2C/g, ",");
  return s ? `?${s}` : "";
}

/** Serializes a route; defaults are omitted so equal states produce equal hashes. */
export function formatRoute(route: Route): string {
  switch (route.name) {
    case "home":
      return "#/";
    case "notfound":
      return route.hash;
    case "changes": {
      const p = route.params;
      return `#/${encodeURIComponent(route.browser)}/changes${query([
        ["weeks", p.weeks !== WEEKS_PAGE ? String(p.weeks) : undefined],
        ["source", p.source.join(",")],
        ["tier", p.tier.join(",")],
        ["action", p.action.join(",")],
        ["type", p.type.join(",")],
        ["backouts", p.backouts ? "1" : undefined],
        ["q", p.q],
        ["group", p.group !== "flag" ? p.group : undefined],
        ["sort", p.sort !== "name" ? p.sort : undefined],
      ])}`;
    }
    case "flags": {
      const p = route.params;
      return `#/${encodeURIComponent(route.browser)}/flags${query([
        ["q", p.q],
        ["status", p.status !== "active" ? p.status : undefined],
        ["source", p.source.join(",")],
        ["tier", p.tier.join(",")],
        ["type", p.type.join(",")],
        ["sort", p.sort !== "name" ? p.sort : undefined],
      ])}`;
    }
    case "flag":
      return `#/${encodeURIComponent(route.browser)}/flag/${encodeURIComponent(route.flag)}`;
  }
}

export const flagHref = (browser: string, flag: string): string =>
  formatRoute({ name: "flag", browser, flag });

export function currentRoute(): Route {
  return parseHash(window.location.hash);
}

/** Changes the hash; `replace` avoids a history entry (used for filter edits). */
export function navigate(route: Route, replace = false): void {
  const hash = formatRoute(route);
  if (hash === window.location.hash) return;
  if (replace) {
    history.replaceState(null, "", hash);
    window.dispatchEvent(new HashChangeEvent("hashchange"));
  } else {
    window.location.hash = hash;
  }
}
