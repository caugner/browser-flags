import type { Variant } from "../data/contract.ts";

const ENV_NAMES: Record<string, string> = {
  NIGHTLY_BUILD: "Nightly",
  NIGHTLY_OR_DEV_EDITION: "Nightly or Developer Edition",
  RELEASE_OR_BETA: "Release or Beta",
  EARLY_BETA_OR_EARLIER: "Early Beta or earlier",
  MOZILLA_OFFICIAL: "official builds",
  ANDROID: "Android",
  IOS: "iOS",
  MOBILE: "mobile",
  DESKTOP: "desktop",
  DEV_EDITION: "Developer Edition",
  XP_UNIX: "Unix",
  XP_WIN: "Windows",
  XP_MACOSX: "macOS",
};

/** Human label for a build-time substitution such as `@IS_NIGHTLY_BUILD@`, or null. */
export function substitutionLabel(value: string): string | null {
  const m = /^@IS_(NOT_)?([A-Z0-9_]+)@$/.exec(value);
  if (!m) return null;
  const name = ENV_NAMES[m[2]!];
  if (!name) return null;
  return m[1] ? `false on ${name}, else true` : `true on ${name}, else false`;
}

/** Label shown for a value: known substitutions are explained, everything else stays raw. */
export function valueLabel(value: string): string {
  return substitutionLabel(value) ?? value;
}

export function truncate(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

export function isUnconditionalSingle(variants: readonly Variant[]): boolean {
  return variants.length === 1 && !variants[0]!.when;
}

/** Plain-text compact form: `value`, or `when: value` rows joined by ` | `. */
export function summarizeVariants(variants: readonly Variant[]): string {
  if (isUnconditionalSingle(variants)) return valueLabel(variants[0]!.value);
  return variants
    .map((v) => (v.when ? `${v.when}: ${valueLabel(v.value)}` : valueLabel(v.value)))
    .join(" | ");
}

/** Short summary for list rows, across sources: the first source decides when they disagree. */
export function summarizeDefs(defs: Record<string, Variant[]>, sources: readonly string[]): string {
  const summaries = sources.map((s) => defs[s]).filter((v): v is Variant[] => !!v);
  if (!summaries.length) return "";
  const first = summaries[0]!;
  const text = compactSummary(first);
  const same = summaries.every((v) => compactSummary(v) === text);
  return same ? text : `${text} (+${summaries.length - 1} differing)`;
}

function compactSummary(variants: readonly Variant[]): string {
  if (isUnconditionalSingle(variants)) return truncate(valueLabel(variants[0]!.value), 60);
  const values = [...new Set(variants.map((v) => valueLabel(v.value)))];
  const shown = truncate(values.slice(0, 2).join(" / "), 60);
  const extra = values.length > 2 ? ` +${values.length - 2}` : "";
  return `${shown}${extra} (${variants.length} variants)`;
}

/** Attribute chips for a variant, in a stable order. */
export function variantAttrs(v: Variant): string[] {
  const out: string[] = [];
  if (v.kind) out.push(v.kind);
  if (v.locked) out.push("locked");
  if (v.sticky) out.push("sticky");
  if (v.mirror) out.push(`mirror: ${v.mirror}`);
  for (const [k, val] of Object.entries(v.meta ?? {})) out.push(`${k}: ${val}`);
  return out;
}
