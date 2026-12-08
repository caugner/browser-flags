import { describe, expect, it } from "vitest";
import { formatWeekRange, isoWeekOf, parseWeekLabel, weekLabelOf, weekRange } from "./isoweek.ts";

describe("weekLabelOf", () => {
  it.each([
    { name: "year end belongs to W53", date: "2020-12-31T12:00:00Z", want: "2020-W53" },
    { name: "Sunday after year end stays in W53", date: "2021-01-03T23:59:59Z", want: "2020-W53" },
    { name: "Monday starts 2021-W01", date: "2021-01-04T00:00:00Z", want: "2021-W01" },
    { name: "2026-12-28 is 2026-W53", date: "2026-12-28T00:00:00Z", want: "2026-W53" },
    { name: "Jan 1 2023 (Sunday) is 2022-W52", date: "2023-01-01T10:00:00Z", want: "2022-W52" },
    { name: "Dec 29 2025 starts 2026-W01", date: "2025-12-29T00:00:00Z", want: "2026-W01" },
    { name: "mid year", date: "2023-09-18T16:45:14Z", want: "2023-W38" },
    { name: "first commit era", date: "1998-03-28T00:00:00Z", want: "1998-W13" },
    { name: "date-only string", date: "2024-02-29", want: "2024-W09" },
  ])("$name", ({ date, want }) => {
    expect(weekLabelOf(date)).toBe(want);
  });

  it("returns numeric parts", () => {
    expect(isoWeekOf("2020-12-31")).toEqual({ year: 2020, week: 53 });
  });
});

describe("parseWeekLabel", () => {
  it.each([
    { name: "valid", label: "2023-W38", want: { year: 2023, week: 38 } },
    { name: "week 54", label: "2023-W54", want: null },
    { name: "week 00", label: "2023-W00", want: null },
    { name: "missing zero pad", label: "2023-W3", want: null },
    { name: "garbage", label: "hello", want: null },
  ])("$name", ({ label, want }) => {
    expect(parseWeekLabel(label)).toEqual(want);
  });
});

describe("weekRange", () => {
  it.each([
    { name: "W53 of 2020", label: "2020-W53", start: "2020-12-28", end: "2021-01-03" },
    { name: "2021-W01", label: "2021-W01", start: "2021-01-04", end: "2021-01-10" },
    { name: "2026-W53", label: "2026-W53", start: "2026-12-28", end: "2027-01-03" },
    { name: "2026-W01 starts in 2025", label: "2026-W01", start: "2025-12-29", end: "2026-01-04" },
    { name: "2023-W38", label: "2023-W38", start: "2023-09-18", end: "2023-09-24" },
  ])("$name", ({ label, start, end }) => {
    const r = weekRange(label);
    expect(r.start.toISOString().slice(0, 10)).toBe(start);
    expect(r.end.toISOString().slice(0, 10)).toBe(end);
  });

  it("round-trips every day of several years", () => {
    for (let t = Date.UTC(2019, 0, 1); t < Date.UTC(2028, 0, 1); t += 86_400_000) {
      const label = weekLabelOf(new Date(t));
      const { start, end } = weekRange(label);
      expect(t).toBeGreaterThanOrEqual(start.getTime());
      expect(t).toBeLessThanOrEqual(end.getTime());
    }
  });

  it("rejects invalid labels", () => {
    expect(() => weekRange("nope")).toThrow(RangeError);
  });
});

describe("formatWeekRange", () => {
  it.each([
    { name: "within a year", label: "2026-W49", want: "Nov 30 to Dec 6, 2026" },
    { name: "across New Year", label: "2026-W53", want: "Dec 28, 2026 to Jan 3, 2027" },
    { name: "within a month", label: "2023-W38", want: "Sep 18 to Sep 24, 2023" },
  ])("$name", ({ label, want }) => {
    expect(formatWeekRange(label)).toBe(want);
  });
});
