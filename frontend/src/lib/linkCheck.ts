/**
 * Where a link in a mail really goes (#268), for the reading pane's hint
 * (hover, long press) and the question before a suspicious one opens:
 *
 * - the target behind Rave's link proxy (`/api/link/<user>?u=<base64url>`);
 * - its host as the server judged it (`LinkHost`, the sender check's
 *   look-alike rules in backend/src/messages/link_hosts.rs): an
 *   international name decoded when it is plain, in punycode when it mixes
 *   alphabets or copies a brand; one the server did not judge (mail
 *   decrypted here) stays in punycode;
 * - a link whose text is itself an address or a domain that is not where it
 *   goes ("shows example.com, goes to example.net").
 */
import type { LinkHost } from "@/types/generated/LinkHost";
import type { LookalikeReason } from "@/types/generated/LookalikeReason";

/** What the reading pane says about a link. */
export interface LinkVerdict {
  /** The real target (behind the link proxy), as an absolute URL. */
  target: string;
  /** Its host as the browser has it (international names in punycode). */
  host: string;
  /** The target as shown: its host as `shownHost`. */
  shown: string;
  /** The host as shown (decoded only when the server found it plain). */
  shownHost: string;
  /** The domain the link's text shows, when that is not where it goes. */
  textHost?: string;
  /** The host mixes alphabets or copies `like`. */
  warning?: LookalikeReason;
  like?: string;
}

/** A link the question comes before. */
export function isSuspicious(v: LinkVerdict): boolean {
  return v.textHost !== undefined || v.warning !== undefined;
}

/** base64url (no padding) to text, null when it is not that. */
function fromBase64Url(s: string): string | null {
  try {
    const b64 = s.replace(/-/g, "+").replace(/_/g, "/");
    const bin = atob(b64 + "=".repeat((4 - (b64.length % 4)) % 4));
    return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
  } catch {
    return null;
  }
}

/** The address a link goes to: behind Rave's link proxy its target. */
export function realTarget(href: string, base: string = typeof window !== "undefined" ? window.location.href : "http://localhost/"): URL | null {
  let url: URL;
  try {
    url = new URL(href, base);
  } catch {
    return null;
  }
  const u = url.searchParams.get("u");
  if (u && /\/api\/link\/[^/]+$/.test(url.pathname) && url.origin === new URL(base).origin) {
    const inner = fromBase64Url(u);
    if (!inner) return null;
    try {
      url = new URL(inner);
    } catch {
      return null;
    }
  } else if (!/^\s*([a-z][a-z0-9+.-]*:|\/\/)/i.test(href)) {
    // A relative link (#top, page.html) goes nowhere from a mail.
    return null;
  }
  return url.protocol === "http:" || url.protocol === "https:" ? url : null;
}

/** A link text that is only an address or a domain (`example.com`, `https://www.example.com/x`). */
const ADDRESS_TEXT = /^(?:https?:\/\/)?((?:[\p{L}\p{N}](?:[\p{L}\p{N}-]*[\p{L}\p{N}])?\.)+\p{L}[\p{L}\p{N}-]{1,62})(?::\d+)?(?:[/?#]\S*)?$/iu;

/** The host a link's text shows when it is an address or a domain (punycode, lower case); null otherwise. */
export function textHost(text: string): string | null {
  const m = text.trim().replace(/[.,;:!?)\]>»"']+$/u, "").match(ADDRESS_TEXT);
  if (!m) return null;
  try {
    return new URL(`http://${m[1]}`).hostname;
  } catch {
    return null;
  }
}

/** Second-level names under which a site's own name comes one label further left (`example.co.uk`). */
const SECOND_LEVEL = new Set(["co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go", "gob", "nic"]);

/** The site of a host: its last two labels, three under `co.uk`-style endings; without `www.`. */
function siteOf(host: string): string {
  const labels = host.toLowerCase().replace(/\.$/, "").split(".");
  const n = labels.length >= 3 && labels[labels.length - 1].length === 2 && SECOND_LEVEL.has(labels[labels.length - 2]) ? 3 : 2;
  return labels.slice(-n).join(".");
}

/** Whether a link that shows `shown` and goes to `host` stays on the same site. */
export function sameSite(shown: string, host: string): boolean {
  const a = shown.toLowerCase().replace(/^www\./, "");
  const b = host.toLowerCase().replace(/^www\./, "");
  return a === b || a.endsWith(`.${b}`) || b.endsWith(`.${a}`) || siteOf(a) === siteOf(b);
}

/** A host as shown: decoded only when the server found the international name plain. */
export function displayHost(host: string, hosts: readonly LinkHost[] | undefined): { shown: string; info?: LinkHost } {
  const info = hosts?.find((h) => h.host === host);
  if (info) return { shown: info.warning ? info.host : info.unicode, info };
  return { shown: host };
}

/**
 * What to say about a link with this `href` and visible `text`, given the
 * hosts the server judged (`MessageDetailResponse.link_hosts`); null for
 * links that go nowhere on the web (mailto:, anchors, webcal:...).
 */
export function checkLink(href: string, text: string, hosts?: readonly LinkHost[]): LinkVerdict | null {
  const url = realTarget(href);
  if (!url || !url.hostname) return null;
  const host = url.hostname;
  const { shown: shownHost, info } = displayHost(host, hosts);
  // Without a user part: "https://example.com@example.net" goes to example.net.
  const shownUrl = `${url.protocol}//${shownHost}${url.port ? `:${url.port}` : ""}${url.pathname}${url.search}${url.hash}`;
  const verdict: LinkVerdict = { target: url.href, host, shown: shownUrl, shownHost };
  if (info?.warning) {
    verdict.warning = info.warning;
    if (info.like) verdict.like = info.like;
  }
  const fromText = textHost(text);
  if (fromText && !sameSite(fromText, host)) verdict.textHost = displayHost(fromText, hosts).shown;
  return verdict;
}
