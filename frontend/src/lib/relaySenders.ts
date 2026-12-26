/**
 * Relay senders: services that mail on behalf of people from one shared
 * address, with the person's name as the display name ("Derek Battams
 * <notifications@github.com>"). For those the circle is the person's letter
 * and the service's image (whatever the address resolves to) a small badge,
 * instead of a column of identical logos.
 *
 * Two ways an address counts as a relay:
 * - the services below (add one by adding an entry), and
 * - the server's list of addresses seen in the user's mail with three or more
 *   clearly different display names (`GET /api/relay-senders`, backend
 *   crates/prefs/src/relay_senders.rs), passed in as `extra`.
 *
 * Mail whose display name is the service itself ("GitHub",
 * "github-actions[bot]", "LinkedIn Messages", the address) keeps the plain
 * service circle.
 */

export interface RelayService {
  /** What the service is called; a display name containing it is the service's own mail. */
  name: string;
  /** More names it signs with ("Jira", "Google Docs"); used the same way. */
  aliases?: string[];
  /**
   * Addresses, lower case. `*` in the local part matches anything (also
   * nothing); a domain starting `*.` matches any subdomain, a domain `*` any domain.
   */
  addresses: string[];
}

/**
 * The services known to mail on behalf of people. Addresses checked against
 * the services' own documentation or mail where possible; for the ones that
 * change sending addresses (Figma, Asana, Notion, Linear) the whole sending
 * subdomain is listed. Anything missing is still found by the server's count.
 */
export const RELAY_SERVICES: RelayService[] = [
  { name: "GitHub", addresses: ["notifications@github.com", "noreply@github.com"] },
  { name: "GitLab", addresses: ["gitlab@*", "noreply@gitlab.com", "*@mg.gitlab.com"] },
  {
    name: "Atlassian",
    aliases: ["Jira", "Confluence", "Jira Software", "Jira Service Management"],
    addresses: ["jira@*.atlassian.net", "confluence@*.atlassian.net", "*@am.atlassian.com"],
  },
  {
    name: "Bitbucket",
    addresses: ["notifications-noreply@bitbucket.org", "commits-noreply@bitbucket.org", "noreply@bitbucket.org"],
  },
  { name: "Slack", addresses: ["notification@slack.com", "notifications@slack.com", "no-reply@slack.com"] },
  {
    name: "Google",
    aliases: ["Google Docs", "Google Sheets", "Google Slides", "Google Drive", "Google Forms", "Google Calendar", "Google Chat"],
    addresses: [
      "comments-noreply@docs.google.com",
      "drive-shares-dm-noreply@google.com",
      "drive-shares-noreply@google.com",
      "calendar-notification@google.com",
    ],
  },
  {
    name: "Microsoft Teams",
    aliases: ["Teams", "SharePoint", "SharePoint Online", "OneDrive", "Microsoft"],
    addresses: ["noreply@email.teams.microsoft.com", "no-reply@sharepointonline.com"],
  },
  {
    name: "LinkedIn",
    addresses: [
      "messages-noreply@linkedin.com",
      "invitations@linkedin.com",
      "notifications-noreply@linkedin.com",
      "messaging-digest-noreply@linkedin.com",
      "inmail-hit-reply@linkedin.com",
    ],
  },
  { name: "Facebook", addresses: ["notification*@facebookmail.com"] },
  { name: "Discord", addresses: ["notifications@discord.com", "noreply@discord.com"] },
  { name: "Figma", addresses: ["*@email.figma.com", "*@emails.figma.com", "no-reply@figma.com"] },
  { name: "Notion", addresses: ["notify@mail.notion.so", "notify@notion.so", "*@mail.notion.so"] },
  { name: "Trello", addresses: ["do-not-reply@trello.com", "noreply@trello.com"] },
  { name: "Asana", addresses: ["no-reply@asana.com", "*@mail.asana.com"] },
  { name: "Linear", addresses: ["notifications@linear.app", "*@updates.linear.app"] },
];

const escape = (s: string) => s.replace(/[.+?^${}()|[\]\\]/g, "\\$&");

/** One address pattern as a regular expression over a lower-case address. */
export function addressPattern(pattern: string): RegExp {
  const at = pattern.lastIndexOf("@");
  const local = escape(pattern.slice(0, at)).replace(/\*/g, "[^@]*");
  const domainPart = pattern.slice(at + 1);
  const domain =
    domainPart === "*"
      ? "[^@]+"
      : domainPart.startsWith("*.")
        ? `(?:[^@.]+\\.)+${escape(domainPart.slice(2))}`
        : escape(domainPart);
  return new RegExp(`^${local}@${domain}$`);
}

const COMPILED = RELAY_SERVICES.map((service) => ({ service, patterns: service.addresses.map(addressPattern) }));

/** The known service mailing from `address`, if any. */
export function relayServiceFor(address: string | null | undefined): RelayService | undefined {
  const a = (address ?? "").trim().toLowerCase();
  if (!a.includes("@")) return undefined;
  return COMPILED.find((c) => c.patterns.some((p) => p.test(a)))?.service;
}

/** The most characters of a display name looked at (as the server). */
const MAX_NAME_CHARS = 200;
/** Most suffixes taken off one name (as the server). */
const MAX_STRIPS = 8;

/** A trailing "(...)" or "[...]" with no bracket of its kind inside, after at least one character. */
function stripBracket(s: string): string {
  const close = s.at(-1);
  if (close !== ")" && close !== "]") return s;
  const open = close === ")" ? "(" : "[";
  const i = s.lastIndexOf(open);
  if (i < 1) return s;
  const inside = s.slice(i + 1, -1);
  if (inside.includes(open) || inside.includes(close)) return s;
  return s.slice(0, i).trim();
}

/** Everything from the first " via " on (any case, any white space), after at least one character. */
function stripVia(s: string): string {
  const i = s.slice(1).search(/\svia\s/iu);
  return i < 0 ? s : s.slice(0, i + 1).trim();
}

/**
 * The person's name in a relay's display name: without "(via Google Docs)",
 * "(Jira)", "[GitHub]", "via LinkedIn" and the quotes some add ("'Anna' via
 * Group"); a trailing "[bot]" stays. The same rules as the server's count,
 * on the first 200 characters, in linear time.
 */
export function stripRelaySuffix(name: string): string {
  let s = Array.from(name.trim().slice(0, MAX_NAME_CHARS * 2))
    .slice(0, MAX_NAME_CHARS)
    .join("")
    .trim();
  for (let round = 0; round < MAX_STRIPS; round++) {
    const before = s;
    // "[bot]" and "(bot)" stay: they say the name is no person's.
    if (!/[([]bot[)\]]$/iu.test(s)) s = stripBracket(s);
    s = stripVia(s);
    const q = s.match(/^(['"])(.*)\1$/u);
    if (q) s = q[2].trim();
    if (s === before) break;
  }
  return s;
}

/** Letters and digits only, lower case: "GitHub Actions" -> "githubactions". */
const squash = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

const words = (s: string) =>
  s
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);

/** Names no person goes by. */
const SERVICE_WORDS = new Set(["noreply", "no-reply", "donotreply", "notification", "notifications", "notify", "team", "support", "bot"]);

/** The address's own name: "github" for notifications@github.com, "gitlab" for gitlab@mg.gitlab.com. */
function domainLabel(domain: string): string {
  const parts = domain.split(".").filter(Boolean);
  if (parts.length < 2) return parts[0] ?? "";
  // example.co.uk, example.com.au: the label before the two-part suffix.
  const twoPart = parts.length >= 3 && parts[parts.length - 2].length <= 3 && parts[parts.length - 1].length === 2;
  return parts[parts.length - (twoPart ? 3 : 2)];
}

/**
 * Whether `name` (already without suffixes) is the service's own name rather
 * than a person's: empty, a bot ("github-actions[bot]", "Renovate Bot"), the
 * address or its local part, or a name with the service's name or the
 * domain's name in it ("GitHub", "LinkedIn Messages", "The Slack Team").
 */
export function isServiceName(name: string, address: string, service?: RelayService): boolean {
  const n = name.trim();
  if (!n || n.includes("@")) return true;
  if (/(?:\[bot\]|\(bot\)|\bbot)$/iu.test(n)) return true;
  const a = address.trim().toLowerCase();
  const [local = "", domain = ""] = a.split("@");
  const sq = squash(n);
  if (!sq || sq === squash(local) || sq === squash(domain)) return true;
  const w = words(n);
  if (w.length > 0 && w.every((x) => SERVICE_WORDS.has(x))) return true;
  const label = squash(domainLabel(domain));
  const names = [label, ...(service ? [service.name, ...(service.aliases ?? [])] : [])].filter((x) => squash(x).length >= 3);
  // The whole name ("Git Hub"), or the service's name as words in it ("Google Docs Team").
  const joined = ` ${w.join(" ")} `;
  return names.some((s) => sq === squash(s) || joined.includes(` ${words(s).join(" ")} `));
}

/**
 * For a relay sender whose display name is a person: the person's name (for
 * the letter and its colour). Undefined for every other sender, and for a
 * relay's own mail.
 */
export function relayPerson(
  name: string | null | undefined,
  address: string | null | undefined,
  extra?: ReadonlySet<string>,
): string | undefined {
  const a = (address ?? "").trim().toLowerCase();
  if (!a.includes("@")) return undefined;
  const service = relayServiceFor(a);
  if (!service && !extra?.has(a)) return undefined;
  const person = stripRelaySuffix(name ?? "");
  return isServiceName(person, a, service) ? undefined : person;
}
