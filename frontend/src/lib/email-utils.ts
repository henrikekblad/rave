import { dropTrackerMarkers } from "@/lib/blockedTrackers";
import { appLocale } from "@/lib/dateLocale";
import { translate } from "@/lib/i18n/runtime";
/**
 * Email utility functions for reply, reply-all, and forward.
 *
 * The quote line ("On <date>, X wrote:") and the forward header are written in
 * the language shown (reader.quote), as Gmail does.
 */

/**
 * Extract a header value from raw email headers.
 * Returns the first match or null.
 */
export function extractHeader(
  rawHeaders: string,
  name: string,
): string | null {
  // Headers can be folded (continued on next line with leading whitespace).
  // Unfold first, then search.
  const unfolded = rawHeaders.replace(/\r?\n(?=[ \t])/g, " ");
  const regex = new RegExp(`^${name}:\\s*(.+)$`, "im");
  const match = unfolded.match(regex);
  return match ? match[1].trim() : null;
}

/**
 * Prepend "Re: " to a subject if not already present.
 */
export function buildReplySubject(subject: string): string {
  if (/^re:\s/i.test(subject)) return subject;
  return `Re: ${subject}`;
}

/**
 * Prepend "Fwd: " to a subject if not already present.
 */
export function buildForwardSubject(subject: string): string {
  if (/^fwd?:\s/i.test(subject)) return subject;
  return `Fwd: ${subject}`;
}

/**
 * Build just the quoted text block for a reply (no leading newline).
 * Used to populate the collapsed quote region in the compose UI.
 */
export function buildReplyQuoteText(
  text: string | null,
  from: string,
  date: string,
): string {
  const formattedDate = formatQuoteDate(date);
  return `${wroteLine(formattedDate, from)}\n${quoteText(text ?? "")}`;
}

/**
 * Build just the quoted HTML block for a reply.
 * Used to populate the collapsed quote region in the compose UI.
 */
export function buildReplyQuoteHtml(
  html: string,
  from: string,
  date: string,
): string {
  const formattedDate = formatQuoteDate(date);
  return `<p>${wroteLine(formattedDate, from)}</p><blockquote style="margin:0 0 0 0.8ex;border-left:1px solid #ccc;padding-left:1ex">${quotableHtml(html)}</blockquote>`;
}

/**
 * Build a quoted reply body from the original message text.
 */
export function buildReplyBody(
  text: string | null,
  from: string,
  date: string,
): string {
  const formattedDate = formatQuoteDate(date);
  const header = `\n${wroteLine(formattedDate, from)}\n`;
  const quoted = quoteText(text ?? "");
  return `\n${header}${quoted}`;
}

/**
 * Build a forwarded message body with a preamble.
 */
export function buildForwardBody(
  text: string | null,
  from: string,
  date: string,
  subject: string,
  to: string,
): string {
  const formattedDate = formatQuoteDate(date);
  const t = translate("reader.quote");
  const lines = [
    "",
    t("forwardedMessage"),
    t("from", { from }),
    t("date", { date: formattedDate }),
    t("subject", { subject }),
    t("to", { to }),
    "",
    text ?? "",
  ];
  return lines.join("\n");
}

/**
 * Build the References header for a reply.
 * Appends the current message's Message-ID to the existing References.
 */
export function buildReferences(
  existingReferences: string | null,
  messageId: string | null,
): string | null {
  if (!messageId) return existingReferences;
  if (!existingReferences) return messageId;
  return `${existingReferences} ${messageId}`;
}

/**
 * Build a quoted reply body in HTML from the original HTML content.
 */
export function buildReplyBodyHtml(
  html: string,
  from: string,
  date: string,
): string {
  const formattedDate = formatQuoteDate(date);
  return [
    '<p></p>',
    `<p>${wroteLine(formattedDate, from)}</p>`,
    `<blockquote style="margin:0 0 0 0.8ex;border-left:1px solid #ccc;padding-left:1ex">${quotableHtml(html)}</blockquote>`,
  ].join("");
}

/**
 * Build a forwarded message body in HTML from the original HTML content.
 */
export function buildForwardBodyHtml(
  html: string,
  from: string,
  date: string,
  subject: string,
  to: string,
): string {
  const formattedDate = formatQuoteDate(date);
  const t = translate("reader.quote");
  return [
    '<p></p>',
    `<p>${t("forwardedMessage")}</p>`,
    `<p>${t("from", { from })}<br>`,
    `${t("date", { date: formattedDate })}<br>`,
    `${t("subject", { subject })}<br>`,
    `${t("to", { to })}</p>`,
    // No rule under the header: the forwarded message has none of its own.
    quotableHtml(html),
  ].join("");
}

/**
 * The user's own HTML to send, looking as it did in the editor: a paragraph
 * there is a line (no space around it), so each gets `margin:0` (mail
 * programs and browsers give <p> a line's margin by default), and an empty
 * paragraph (a blank line) gets a <br>, or it has no height at all.
 */
export function outgoingHtml(html: string): string {
  return html
    .replace(/<p(\s[^>]*)?>/gi, (_m, attrs: string | undefined) => {
      const a = attrs ?? "";
      const style = /\sstyle\s*=\s*"([^"]*)"/i.exec(a);
      if (!style) return `<p${a} style="margin:0">`;
      if (/(^|;)\s*margin\s*:/i.test(style[1])) return `<p${a}>`;
      return `<p${a.replace(style[0], ` style="margin:0;${style[1]}"`)}>`;
    })
    .replace(/<p(\s[^>]*)?><\/p>/gi, (_m, attrs: string | undefined) => `<p${attrs ?? ""}><br></p>`);
}

/**
 * Another message's HTML to put inside ours (a quote or a forward): its
 * document shell and <head> go, so the <style> rules there (Outlook's
 * `P {margin:0}`) do not apply to the whole reply, and so do the marks where
 * trackers were.
 */
export function quotableHtml(html: string): string {
  return dropTrackerMarkers(html)
    .replace(/<!doctype[^>]*>/gi, "")
    .replace(/<head[\s>][\s\S]*?<\/head>/gi, "")
    .replace(/<\/?(?:html|body)(?:\s[^>]*)?>/gi, "")
    .trim();
}

// --- Internal helpers ---

function wroteLine(date: string, from: string): string {
  return translate("reader.quote")("wrote", { date, from });
}

function quoteText(text: string): string {
  return text
    .split("\n")
    .map((line) => `> ${line}`)
    .join("\n");
}

function formatQuoteDate(iso: string): string {
  try {
    const date = new Date(iso);
    return date.toLocaleString(appLocale(), {
      month: "short",
      day: "numeric",
      year: "numeric",
      hour: "numeric",
      minute: "2-digit",
    });
  } catch {
    return iso;
  }
}
