export function formatBytes(bytes?: number | null): string {
  if (bytes == null) return "";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i++;
  }
  return `${value.toFixed(value >= 10 ? 0 : 1)} ${units[i]}`;
}

export function timeAgo(unixSeconds: number): string {
  const seconds = Math.max(0, Math.floor(Date.now() / 1000 - unixSeconds));
  if (seconds < 60) return "just now";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  return `${days}d ago`;
}

/** 86400 -> "a day", 7200 -> "2 hours", 1800 -> "30 minutes". */
export function formatSpan(seconds: number): string {
  const plural = (n: number, unit: string) => (n === 1 ? `a ${unit}` : `${n} ${unit}s`);
  if (seconds % 86400 === 0) return plural(seconds / 86400, "day");
  if (seconds >= 3600) return plural(Math.round(seconds / 3600), "hour");
  return plural(Math.max(1, Math.round(seconds / 60)), "minute");
}
