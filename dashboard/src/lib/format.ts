/** `2023-09-22` from an ISO date-time (UTC). */
export const formatDate = (iso: string): string => iso.slice(0, 10);

/** `2023-09-22 17:25 UTC` */
export const formatDateTime = (iso: string): string =>
  `${iso.slice(0, 10)} ${iso.slice(11, 16)} UTC`;

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
}
