/** 通用数值与时间格式化工具。 */

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** 0..1 比例转为百分比整数文本。 */
export function toPercent(ratio: number): number {
  return Math.round(clamp(ratio, 0, 1) * 100);
}

/** 把时间戳格式化为中文相对时间（刚刚 / N 分钟前 / N 小时前 / 昨天 / N 天前 / 日期）。 */
export function formatRelativeTime(timestamp: number | null | undefined, now = Date.now()): string {
  if (!timestamp) {
    return "尚未阅读";
  }
  const diff = Math.max(0, now - timestamp);
  const minute = 60_000;
  const hour = 3_600_000;
  const day = 86_400_000;
  if (diff < minute) {
    return "刚刚";
  }
  if (diff < hour) {
    return `${Math.floor(diff / minute)} 分钟前`;
  }
  if (diff < day) {
    return `${Math.floor(diff / hour)} 小时前`;
  }
  if (diff < 2 * day) {
    return "昨天";
  }
  if (diff < 7 * day) {
    return `${Math.floor(diff / day)} 天前`;
  }
  const date = new Date(timestamp);
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const dayOfMonth = String(date.getDate()).padStart(2, "0");
  const sameYear = date.getFullYear() === new Date(now).getFullYear();
  return sameYear ? `${month} 月 ${dayOfMonth} 日` : `${date.getFullYear()}-${month}-${dayOfMonth}`;
}
