import { formatDate as fmtDate, formatDateTime as fmtDateTime, formatFileSize, formatRelative } from "@/lib/i18n/format";

/** Bytes as "512 kB", "3.4 MB", "1.2 GB" (in the language shown). */
export function formatSize(n: number): string {
  return formatFileSize(n, [0, 1, 2, 2]);
}

/** A date and time (Unix seconds), in the chosen date format. */
export function formatDateTime(unix: number): string {
  return fmtDateTime(unix * 1000);
}

/** A date (Unix seconds), in the chosen date format. */
export function formatDate(unix: number): string {
  return fmtDate(unix * 1000);
}

/** "Just now", "5 min ago", "3 hr ago", or the date and time. */
export function formatAgo(unix: number, now: number = Date.now() / 1000): string {
  return formatRelative(unix * 1000, { now: new Date(now * 1000), style: "short" });
}

/** A sentence ending in a short time ("vor 33 Min.") keeps one full stop. */
export function oneFullStop(sentence: string): string {
  return sentence.replace(/\.\.$/, ".");
}
