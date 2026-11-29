// Which days the activity graph shows: the last six months or the last year, starting on a
// Sunday so every column is a whole week.
export type Span = '6m' | '1y';

const DAYS: Record<Span, number> = { '6m': 26 * 7, '1y': 52 * 7 };

export function heatSlice<T extends { date: string }>(days: T[], span: Span): T[] {
  const tail = days.slice(-DAYS[span] - 6);
  const start = tail.findIndex((d) => new Date(`${d.date}T00:00:00Z`).getUTCDay() === 0);
  const aligned = start < 0 ? tail : tail.slice(start);
  return aligned;
}
