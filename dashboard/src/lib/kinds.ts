import type { Action, FlagEvent, Variant } from "../data/contract.ts";
import { valueType } from "./values.ts";

/** An event's action, with boolean `changed` events split by what happened to the value. */
export type ChangeKind = Action | "enabled" | "shipping" | "disabled";

export const KINDS: readonly ChangeKind[] = [
  "added",
  "removed",
  "enabled",
  "shipping",
  "disabled",
  "changed",
  "moved",
];

type Truth = "true" | "false" | "mixed";

const SUBSTITUTION = /^@IS_(NOT_)?[A-Z0-9_]+@$/;
const CHANNEL = /NIGHTLY|BETA|RELEASE|DEV_EDITION/;

/** Whether boolean variants are all true, all false or depend on the build; null otherwise. */
function truth(variants: readonly Variant[] | undefined): Truth | null {
  if (!variants?.length) return null;
  let t = false;
  let f = false;
  for (const v of variants) {
    if (valueType(v.type) !== "boolean") return null;
    if (v.value === "true") t = true;
    else if (v.value === "false") f = true;
    else if (SUBSTITUTION.test(v.value)) t = f = true;
    else return null;
  }
  return t && f ? "mixed" : t ? "true" : "false";
}

const byChannel = (variants: readonly Variant[]) =>
  variants.some((v) => CHANNEL.test(v.when ?? "") || CHANNEL.test(v.value));

/** Order of Blink statuses; a flag without a `status` variant is off. */
const STATUS_RANK: Record<string, number> = { "": 0, test: 1, experimental: 2, stable: 3 };

const baseStatus = (variants: readonly Variant[] | undefined): string =>
  variants?.find((v) => v.type === "status" && !v.when)?.value ?? "";

/** Blink status change judged by the unconditional variant; null when not a status change. */
function statusKind(e: Pick<FlagEvent, "before" | "after">): ChangeKind | null {
  if (![...(e.before ?? []), ...(e.after ?? [])].some((v) => v.type === "status")) return null;
  const before = baseStatus(e.before);
  const after = baseStatus(e.after);
  const [rb, ra] = [STATUS_RANK[before], STATUS_RANK[after]];
  if (rb === undefined || ra === undefined || rb === ra) return "changed";
  if (ra < rb) return "disabled";
  return after === "stable" ? "shipping" : "enabled";
}

/**
 * `enabled` when a boolean becomes true somewhere it was false, `disabled` for the reverse,
 * `shipping` when a channel-dependent value (such as Nightly only) becomes true everywhere.
 */
export function changeKind(e: Pick<FlagEvent, "action" | "before" | "after">): ChangeKind {
  if (e.action !== "changed") return e.action;
  const status = statusKind(e);
  if (status) return status;
  const before = truth(e.before);
  const after = truth(e.after);
  if (!before || !after || before === after) return "changed";
  if (after === "true") return before === "mixed" && byChannel(e.before!) ? "shipping" : "enabled";
  if (after === "false") return "disabled";
  return before === "false" ? "enabled" : "disabled";
}

export const emptyCounts = () =>
  Object.fromEntries(KINDS.map((k) => [k, 0])) as Record<ChangeKind, number>;
