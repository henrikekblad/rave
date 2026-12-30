/**
 * A recipient pasted from a link ("mailto:anna@example.com?subject=Hi", or
 * "Anna <mailto:anna@example.com>") as the plain address. The server does the
 * same, so a queued send never carries "mailto:".
 */
export function cleanRecipient(raw: string): string {
  const strip = (s: string): string => {
    const t = s.trim();
    if (!/^mailto:/i.test(t)) return t;
    const address = t.slice(7).split("?")[0].trim();
    try {
      return decodeURIComponent(address);
    } catch {
      return address;
    }
  };
  const t = raw.trim();
  const open = t.indexOf("<");
  if (open >= 0 && t.endsWith(">")) return `${t.slice(0, open)}<${strip(t.slice(open + 1, -1))}>`;
  return strip(t);
}

/**
 * Whether a recipient ("anna@example.com" or "Anna <anna@example.com>") has an
 * address that can be sent to: something@domain.tld, no spaces. A chip made
 * from half-typed text ("anna@", committed when the field lost focus) is shown
 * as wrong so it is fixed before sending.
 */
export function recipientAddressValid(recipient: string): boolean {
  const t = recipient.trim();
  const open = t.lastIndexOf("<");
  const address = open >= 0 && t.endsWith(">") ? t.slice(open + 1, -1).trim() : t;
  return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>.]+$/.test(address);
}
