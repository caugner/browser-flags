import type { Variant } from "../data/contract.ts";

/**
 * The milestone a Chromium flag expired in, or null. A flag with expiry `E` is expired from
 * milestone `E + 1` on; `-1`, no expiry and the never-expire list keep it alive.
 */
export function expiredSince(
  defs: Record<string, readonly Variant[]>,
  trunk: number,
): number | null {
  if (defs["flag-never-expire"]?.some((v) => v.value === "true")) return null;
  const value = defs["flag-metadata"]?.find((v) => v.type === "milestone")?.value;
  if (value === undefined || !/^\d+$/.test(value)) return null;
  const expiry = Number(value);
  return expiry < trunk ? expiry + 1 : null;
}
