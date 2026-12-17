import type { Variant } from "../data/contract.ts";

export type ValueType = "boolean" | "number" | "string";
export const VALUE_TYPES: readonly ValueType[] = ["boolean", "number", "string"];

/** `bool`, `RelaxedAtomicBool` -> boolean; `int32_t`, `AtomicFloat` -> number; `String`, `color`, `font` -> string. */
export function valueType(type: string): ValueType | null {
  if (/bool$/i.test(type)) return "boolean";
  if (/(int\d*(_t)?|float)$/i.test(type)) return "number";
  if (/string$|^(color|font)$/i.test(type)) return "string";
  return null;
}

/** Value types present in some variants, in `VALUE_TYPES` order. */
export function valueTypes(variants: Iterable<Variant>): ValueType[] {
  const found = new Set<ValueType>();
  for (const v of variants) {
    const t = valueType(v.type);
    if (t) found.add(t);
  }
  return VALUE_TYPES.filter((t) => found.has(t));
}

const ENV_NAMES: Record<string, string> = {
  NIGHTLY_BUILD: "Nightly",
  NIGHTLY_OR_DEV_EDITION: "Nightly or Developer Edition",
  RELEASE_OR_BETA: "Release or Beta",
  EARLY_BETA_OR_EARLIER: "Early Beta or earlier",
  MOZILLA_OFFICIAL: "official builds",
  ANDROID: "Android",
  IOS: "iOS",
  XP_IOS: "iOS",
  MOZ_WIDGET_ANDROID: "Android",
  DEBUG: "debug builds",
  MOBILE: "mobile",
  DESKTOP: "desktop",
  DEV_EDITION: "Developer Edition",
  XP_UNIX: "Unix",
  XP_WIN: "Windows",
  XP_MACOSX: "macOS",
};

/** `Nightly only`, `all but Nightly`, or `2 on Nightly, else 0`. */
function envLabel(name: string, on: string, off: string): string {
  if (on === "true" && off === "false") return `${name} only`;
  if (on === "false" && off === "true") return `all but ${name}`;
  return `${on} on ${name}, else ${off}`;
}

/** Human label for a build-time substitution such as `@IS_NIGHTLY_BUILD@`, or null. */
export function substitutionLabel(value: string): string | null {
  const m = /^@IS_(NOT_)?([A-Z0-9_]+)@$/.exec(value);
  if (!m) return null;
  const name = ENV_NAMES[m[2]!];
  if (!name) return null;
  return m[1] ? envLabel(name, "false", "true") : envLabel(name, "true", "false");
}

/**
 * Label for exactly two variants under `defined(X)` and `!defined(X)` that differ only in
 * value, such as `Nightly only`; null for anything else.
 */
export function conditionLabel(variants: readonly Variant[]): string | null {
  if (variants.length !== 2) return null;
  const parsed = variants.map((v) => /^\s*(!)?\s*defined\(\s*(\w+)\s*\)\s*$/.exec(v.when ?? ""));
  const [a, b] = parsed;
  if (!a || !b || a[2] !== b[2] || !a[1] === !b[1]) return null;
  const name = ENV_NAMES[a[2]!];
  if (!name) return null;
  const [va, vb] = variants as [Variant, Variant];
  const rest = (v: Variant) => JSON.stringify([v.type, ...variantAttrs(v)]);
  if (rest(va) !== rest(vb)) return null;
  const [on, off] = a[1] ? [vb, va] : [va, vb];
  return envLabel(name, valueLabel(on.value, on.type), valueLabel(off.value, off.type));
}

/** Whether variants read as one value: a single unconditional one or a `conditionLabel` pair. */
export function isSimple(variants: readonly Variant[]): boolean {
  return isUnconditionalSingle(variants) || conditionLabel(variants) !== null;
}

const PLATFORMS: Record<string, string> = {
  kOsAll: "all platforms",
  kOsDesktop: "desktop",
  kOsWin: "Windows",
  kOsMac: "macOS",
  kOsLinux: "Linux",
  kOsCrOS: "ChromeOS",
  kOsAndroid: "Android",
  kOsIos: "iOS",
  kOsFuchsia: "Fuchsia",
  kOsLacros: "Lacros",
  kOsCrOSOwnerOnly: "ChromeOS (owner only)",
};

/** `kOsLinux | kOsMac` -> `Linux, macOS`; `0` -> `no platforms`; unknown tokens stay raw. */
function platformLabel(mask: string): string {
  if (mask.trim() === "0") return "no platforms";
  return mask
    .split("|")
    .map((t) => t.trim())
    .map((t) => PLATFORMS[t] ?? t)
    .join(", ");
}

/** Label for Chromium values by variant type, or null when the type has none. */
function typedLabel(value: string, type: string): string | null {
  if (type === "status") return value === "" ? "no status" : null;
  if (type === "milestone") {
    if (value === "") return "no expiry";
    if (value === "-1") return "never expires";
    return /^\d+$/.test(value) ? `expires after M${value}` : null;
  }
  if (type === "never-expire") return value === "true" ? "never expires" : null;
  if (type.endsWith("_VALUE_TYPE")) return platformLabel(value);
  return null;
}

/** Label shown for a value: known substitutions are explained, everything else stays raw. */
export function valueLabel(value: string, type = ""): string {
  const typed = typedLabel(value, type);
  if (typed !== null) return typed;
  // Override prefs read by LookAndFeel (lookandfeel-cpp) have no default, stored as "".
  if (value === "") return "no default";
  return substitutionLabel(value) ?? value;
}

/** Whether `valueLabel` rewrites the value for this type, so the raw value belongs in a tooltip. */
export const hasTypedLabel = (value: string, type: string): boolean =>
  typedLabel(value, type) !== null;

/** `platform=Android` (Blink) reads as `Android`; other conditions stay raw. */
export function whenLabel(when: string): string {
  return /^platform=./.test(when) ? when.slice("platform=".length) : when;
}

export function truncate(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

export function isUnconditionalSingle(variants: readonly Variant[]): boolean {
  return variants.length === 1 && !variants[0]!.when;
}

/** Plain-text compact form: `value`, or `when: value` rows joined by ` | `. */
export function summarizeVariants(variants: readonly Variant[]): string {
  if (isUnconditionalSingle(variants)) return valueLabel(variants[0]!.value, variants[0]!.type);
  const cond = conditionLabel(variants);
  if (cond) return cond;
  return variants
    .map((v) => {
      const label = valueLabel(v.value, v.type);
      return v.when ? `${whenLabel(v.when)}: ${label}` : label;
    })
    .join(" | ");
}

const EXPIRY_TYPES = new Set(["milestone", "never-expire"]);

/** Short summary for list rows, across sources: the first source decides when they disagree. */
export function summarizeDefs(defs: Record<string, Variant[]>, sources: readonly string[]): string {
  const present = sources.map((s) => defs[s]).filter((v): v is Variant[] => !!v);
  // Expiry sources describe the flag's lifetime, not its value, so they never "differ".
  const valued = present.filter((vs) => !vs.every((v) => EXPIRY_TYPES.has(v.type)));
  const all = valued.length ? valued : present;
  // Else a name also in a pref file would read as differing from its override entry.
  const withValue = all.filter((vs) => !vs.every((v) => v.value === ""));
  const summaries = withValue.length ? withValue : all;
  if (!summaries.length) return "";
  const first = summaries[0]!;
  const text = compactSummary(first);
  const same = summaries.every((v) => compactSummary(v) === text);
  return same ? text : `${text} (+${summaries.length - 1} differing)`;
}

function compactSummary(variants: readonly Variant[]): string {
  if (isUnconditionalSingle(variants))
    return truncate(valueLabel(variants[0]!.value, variants[0]!.type), 60);
  const cond = conditionLabel(variants);
  if (cond) return truncate(cond, 60);
  const values = [...new Set(variants.map((v) => valueLabel(v.value, v.type)))];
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
