"use client";

import { useQuery } from "@tanstack/react-query";
import { apiGet } from "@/lib/api";
import type { Contact, ContactsResponse } from "@/types/contact";

const PAGE = 200;

/** Every contact, in pages of 200 (a few thousand is a few requests). */
export function useAllContacts() {
  return useQuery({
    // Under "contacts": every contact write invalidates ["contacts"], which
    // reloads this too (create, edit, delete, import, a synced address book).
    queryKey: ["contacts", "all"],
    queryFn: async () => {
      const all: Contact[] = [];
      for (;;) {
        const page = await apiGet<ContactsResponse>(`/contacts?limit=${PAGE}&offset=${all.length}`);
        all.push(...page.contacts);
        if (page.contacts.length === 0 || all.length >= page.total_count) break;
      }
      return all;
    },
    staleTime: 60_000,
  });
}

/** The index: "#" (numbers and symbols), A–Z, then Å Ä Ö. */
export const INDEX_LETTERS = ["#", ..."ABCDEFGHIJKLMNOPQRSTUVWXYZÅÄÖ"];
const RANK = new Map(INDEX_LETTERS.map((l, i) => [l, i]));

/**
 * What a contact is listed under: its name, else its address, else (a
 * contact without an address) its company, else its first phone number.
 */
export function displayName(c: Contact): string {
  return (
    (c.name || "").trim() ||
    (c.email || "").trim() ||
    (c.company || "").trim() ||
    (c.phones ?? []).map((p) => p.value.trim()).find(Boolean) ||
    ""
  );
}

/** Whether the contact has an address to write to (contacts may have only a phone number). */
export function hasAddress(c: Pick<Contact, "email">): boolean {
  return Boolean((c.email || "").trim());
}

/**
 * The line under a contact's name in lists: its address, or for a contact
 * without one its first phone number; none when that is already what it is
 * listed under.
 */
export function secondLine(c: Contact): string {
  const shown = displayName(c);
  const line = hasAddress(c) ? c.email.trim() : (c.phones ?? []).map((p) => p.value.trim()).find(Boolean) || "";
  return line === shown ? "" : line;
}

/**
 * The index letter: A–Z and Å Ä Ö, other accents folded (É → E), Æ and Ø
 * under Ä and Ö as Swedish sorts them, "#" for the rest (digits, symbols,
 * other scripts).
 */
export function indexLetter(text: string): string {
  const first = text.trim().toUpperCase().charAt(0);
  if (!first) return "#";
  if ("ÅÄÖ".includes(first)) return first;
  if (first === "Æ") return "Ä";
  if (first === "Ø") return "Ö";
  const folded = first.normalize("NFD").replace(/\p{M}/gu, "");
  return /^[A-Z]$/.test(folded) ? folded : "#";
}

const collator = new Intl.Collator("sv", { sensitivity: "base", numeric: true });

/** A contact in the list, with what sorting and searching need worked out once. */
export interface IndexedContact {
  contact: Contact;
  letter: string;
  /** Lower-case name, addresses, company, phones, postal addresses and notes, for the search. */
  haystack: string;
}

/**
 * Contacts in index order: by letter ("#" first, then A–Ö), then by name (or
 * address) in Swedish order within it. Sorting by letter first keeps each
 * letter's contacts together even where the collation would not (Ü sorts as
 * Y in Swedish but is listed under U).
 */
export function indexContacts(list: Contact[]): IndexedContact[] {
  const rows = list.map((contact) => {
    const name = displayName(contact);
    return {
      contact,
      name,
      letter: indexLetter(name),
      haystack: [
        contact.name,
        contact.email,
        contact.company,
        ...(contact.emails ?? []).map((e) => e.value),
        ...(contact.phones ?? []).map((p) => p.value),
        ...(contact.addresses ?? []).flatMap((a) => [a.street, a.postal_code, a.city, a.region, a.country]),
        contact.notes,
      ]
        .filter(Boolean)
        .join("\n")
        .toLowerCase(),
    };
  });
  rows.sort((a, b) => RANK.get(a.letter)! - RANK.get(b.letter)! || collator.compare(a.name, b.name));
  return rows.map(({ contact, letter, haystack }) => ({ contact, letter, haystack }));
}

/** The contacts matching a search (any part of the name, an address, the company, a phone, a
 * postal address or the notes). */
export function filterContacts(rows: IndexedContact[], search: string): IndexedContact[] {
  const q = search.trim().toLowerCase();
  return q ? rows.filter((r) => r.haystack.includes(q)) : rows;
}

/** Contacts in index order (see indexContacts). */
export function sortContacts(list: Contact[]): Contact[] {
  return indexContacts(list).map((r) => r.contact);
}
