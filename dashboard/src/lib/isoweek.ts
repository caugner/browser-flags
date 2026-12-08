const DAY_MS = 86_400_000;
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

export interface IsoWeek {
  year: number;
  week: number;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** ISO 8601 week of a UTC instant. */
export function isoWeekOf(date: Date | string): IsoWeek {
  const d = new Date(date);
  const day = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate()));
  // The Thursday of this week decides the ISO year.
  const dow = day.getUTCDay() || 7;
  day.setUTCDate(day.getUTCDate() + 4 - dow);
  const year = day.getUTCFullYear();
  const jan1 = Date.UTC(year, 0, 1);
  return { year, week: Math.floor((day.getTime() - jan1) / DAY_MS / 7) + 1 };
}

export function formatWeekLabel({ year, week }: IsoWeek): string {
  return `${year}-W${pad(week)}`;
}

export function weekLabelOf(date: Date | string): string {
  return formatWeekLabel(isoWeekOf(date));
}

export function parseWeekLabel(label: string): IsoWeek | null {
  const m = /^(\d{4})-W(0[1-9]|[1-4]\d|5[0-3])$/.exec(label);
  return m ? { year: Number(m[1]), week: Number(m[2]) } : null;
}

/** Monday and Sunday (both 00:00 UTC) of an ISO week. */
export function weekRange(label: string): { start: Date; end: Date } {
  const parsed = parseWeekLabel(label);
  if (!parsed) throw new RangeError(`Invalid ISO week label: ${label}`);
  // Jan 4 is always in week 1.
  const jan4 = new Date(Date.UTC(parsed.year, 0, 4));
  const monday1 = jan4.getTime() - ((jan4.getUTCDay() || 7) - 1) * DAY_MS;
  const start = new Date(monday1 + (parsed.week - 1) * 7 * DAY_MS);
  return { start, end: new Date(start.getTime() + 6 * DAY_MS) };
}

const md = (d: Date) => `${MONTHS[d.getUTCMonth()]} ${d.getUTCDate()}`;

/** `Dec 1 to Dec 7, 2026`, with years on both ends when the week spans New Year. */
export function formatWeekRange(label: string): string {
  const { start, end } = weekRange(label);
  const sy = start.getUTCFullYear();
  const ey = end.getUTCFullYear();
  return sy === ey
    ? `${md(start)} to ${md(end)}, ${ey}`
    : `${md(start)}, ${sy} to ${md(end)}, ${ey}`;
}
