export type UsageDateRange = [startDay: number, endDay: number];
export type UsagePeriod = 0 | 7 | 30;

// The reference range runs from the same local day last week through today.
export function usageDateRange(days: UsagePeriod, now = new Date()): UsageDateRange {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const start = new Date(today);
  start.setDate(start.getDate() - days);
  return [start.getTime(), today.getTime()];
}

export function usageTimeBounds([start, end]: UsageDateRange) {
  const until = new Date(end);
  until.setDate(until.getDate() + 1);
  return { start, until: until.getTime() };
}

const localTimestamp = new Intl.DateTimeFormat("sv-SE", {
  year: "numeric", month: "2-digit", day: "2-digit",
  hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
});

export function formatUsageTime(timestamp: string) {
  return localTimestamp.format(new Date(timestamp));
}
