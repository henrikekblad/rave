import { BellRing, Briefcase, House, PhoneCall, Printer, Smartphone, type LucideIcon } from "lucide-react";
import type { EntryKind } from "@/types/contact";

/** The kinds a phone number can be given in the contact form (types, as kept). */
export const PHONE_KINDS: string[][] = [["cell"], ["home"], ["work"], ["main"], ["home", "fax"], ["work", "fax"], ["fax"], ["pager"], []];
/** The kinds an address (email or postal) can be given. */
export const EMAIL_KINDS: string[][] = [["home"], ["work"], []];

/** A birthday (`YYYY-MM-DD`, or `--MM-DD` without the year) as the locale writes it. */
export function formatBirthday(birthday: string, locale: string): string {
  const m = birthday.match(/^(\d{4}|-)-(\d{2})-(\d{2})$/);
  if (!m) return birthday;
  const noYear = m[1] === "-";
  const date = new Date(Date.UTC(noYear ? 2000 : Number(m[1]), Number(m[2]) - 1, Number(m[3])));
  return date.toLocaleDateString(locale, { day: "numeric", month: "long", ...(noYear ? {} : { year: "numeric" }), timeZone: "UTC" });
}

/** The lines of a postal address as shown: street lines, postal code and city, region, country. */
export function postalLines(a: { street: string; city: string; region: string; postal_code: string; country: string }): string[] {
  const place = [a.postal_code, a.city].filter(Boolean).join(" ");
  return [...a.street.split("\n"), place, a.region, a.country].map((l) => l.trim()).filter(Boolean);
}

/** A kind's types as one string (the form's select value). */
export function kindKey(types: string[]): string {
  return types.join(" ");
}

/** Message keys (under `contacts.kind`) naming kinds. */
export type KindName = "cell" | "home" | "work" | "main" | "fax" | "faxHome" | "faxWork" | "pager";

/** The message key naming a kind's types, or null: none to show. */
export function kindName(types: string[]): KindName | null {
  const has = (t: string) => types.includes(t);
  if (has("fax")) return has("home") ? "faxHome" : has("work") ? "faxWork" : "fax";
  if (has("pager")) return "pager";
  if (has("cell")) return "cell";
  if (has("main")) return "main";
  if (has("work")) return "work";
  if (has("home")) return "home";
  return null;
}

/** What a kind is called: its own label, else the name of its types (`t` is `contacts.kind`), or "". */
export function kindText(kind: EntryKind | undefined, t: (key: KindName) => string): string {
  if (!kind) return "";
  if (kind.label) return kind.label;
  const name = kindName(kind.types);
  return name ? t(name) : "";
}

/** The icon of a kind, the same for phones, email and postal addresses: a
 * fax, a pager, a mobile, a main number, work, home; `plain` (the entry's
 * own: a phone, an envelope, a pin) when it has none of them. */
export function kindIcon(types: string[] | undefined, plain: LucideIcon): LucideIcon {
  const has = (t: string) => types?.includes(t) ?? false;
  if (has("fax")) return Printer;
  if (has("pager")) return BellRing;
  if (has("cell")) return Smartphone;
  if (has("main")) return PhoneCall;
  if (has("work")) return Briefcase;
  if (has("home")) return House;
  return plain;
}
