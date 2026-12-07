import { BellRing, Phone, Printer, Smartphone, type LucideIcon } from "lucide-react";
import type { EntryKind } from "@/types/contact";

/** The kinds a phone number can be given in the contact form (types, as kept). */
export const PHONE_KINDS: string[][] = [["cell"], ["home"], ["work"], ["main"], ["home", "fax"], ["work", "fax"], ["fax"], ["pager"], []];
/** The kinds an address can be given. */
export const EMAIL_KINDS: string[][] = [["home"], ["work"], []];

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

/** The icon of a phone number: a mobile, a fax, a pager or a phone. */
export function phoneIcon(types: string[] | undefined): LucideIcon {
  if (types?.includes("fax")) return Printer;
  if (types?.includes("pager")) return BellRing;
  if (types?.includes("cell")) return Smartphone;
  return Phone;
}
