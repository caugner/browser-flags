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

/**
 * `enabled` when a boolean becomes true somewhere it was false, `disabled` for the reverse,
 * `shipping` when a channel-dependent value (such as Nightly only) becomes true everywhere.
 */
export function changeKind(e: Pick<FlagEvent, "action" | "before" | "after">): ChangeKind {
  if (e.action !== "changed") return e.action;
  const before = truth(e.before);
  const after = truth(e.after);
  if (!before || !after || before === after) return "changed";
  if (after === "true") return before === "mixed" && byChannel(e.before!) ? "shipping" : "enabled";
  if (after === "false") return "disabled";
  return before === "false" ? "enabled" : "disabled";
}

export const emptyCounts = () =>
  Object.fromEntries(KINDS.map((k) => [k, 0])) as Record<ChangeKind, number>;
