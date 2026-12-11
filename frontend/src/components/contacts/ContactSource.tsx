"use client";

import { BookUser } from "lucide-react";
import { cn } from "@/lib/utils";
import { GoogleIcon } from "@/components/shared/GoogleIcon";
import { useTranslations } from "@/lib/i18n";
import type { ContactBook } from "@/types/contact";

/** What the contacts list shows: everyone, Rave's own (no address book), or one book. */
export type SourceFilter = "all" | "rave" | number;

const SOURCE_KEY = "rave-contacts-source";

/** The source chosen on this device (`all` when none, or storage is off). */
export function readSourceFilter(): SourceFilter {
  try {
    const v = localStorage.getItem(SOURCE_KEY);
    if (v === "rave") return "rave";
    const id = v?.startsWith("book:") ? Number(v.slice(5)) : NaN;
    return Number.isInteger(id) ? id : "all";
  } catch {
    return "all";
  }
}

export function storeSourceFilter(source: SourceFilter) {
  try {
    if (source === "all") localStorage.removeItem(SOURCE_KEY);
    else localStorage.setItem(SOURCE_KEY, typeof source === "number" ? `book:${source}` : source);
  } catch {
    // Storage off (private window): the choice lasts this visit only.
  }
}

/** The group filter: everyone (`null`), the starred contacts, or a group by id. */
export type GroupFilter = null | "favorites" | { group: string };

const GROUP_KEY = "rave-contacts-group";

/** The group filter chosen on this device (everyone when none, or storage is off). */
export function readGroupFilter(): GroupFilter {
  try {
    const v = localStorage.getItem(GROUP_KEY);
    if (v === "favorites") return "favorites";
    return v?.startsWith("group:") && v.length > 6 ? { group: v.slice(6) } : null;
  } catch {
    return null;
  }
}

export function storeGroupFilter(filter: GroupFilter) {
  try {
    if (filter === null) localStorage.removeItem(GROUP_KEY);
    else localStorage.setItem(GROUP_KEY, filter === "favorites" ? filter : `group:${filter.group}`);
  } catch {
    // Storage off (private window): the choice lasts this visit only.
  }
}

/** Whether a contact is in the chosen source. */
export function inSource(bookId: number | null | undefined, source: SourceFilter): boolean {
  if (source === "all") return true;
  if (source === "rave") return bookId == null;
  return bookId === source;
}

/** A book by name: "Google · account" for Google, "Book · account" for a calendar & contacts account. */
export function bookLabel(book: ContactBook): string {
  return book.kind === "google" ? `Google · ${book.account}` : `${book.name} · ${book.account}`;
}

/** The book's name and account in words, and whether it is read-only (tooltips, screen readers). */
export function useBookTitle() {
  const t = useTranslations("contacts");
  return (book: ContactBook) => {
    const from = book.kind === "google" ? t("source.fromGoogle", { account: book.account }) : t("card.fromBook", { book: book.name, account: book.account });
    return book.can_write ? from : `${from} · ${t("source.readOnly")}`;
  };
}

/** Google's G for a Google account's contacts, a book for a calendar & contacts account's. */
export function BookIcon({ book, className }: { book: ContactBook; className?: string }) {
  return book.kind === "google" ? (
    <GoogleIcon className={className} />
  ) : (
    <BookUser className={cn("text-muted-foreground", className)} aria-hidden="true" />
  );
}

/** A small icon of where a contact is kept, its book and account as tooltip and label. */
export function SourceBadge({ book, className }: { book: ContactBook; className?: string }) {
  const title = useBookTitle()(book);
  return (
    <span
      role="img"
      aria-label={title}
      title={title}
      data-testid="contact-source-icon"
      data-kind={book.kind ?? "carddav"}
      className={cn("inline-flex shrink-0 items-center", className)}
    >
      <BookIcon book={book} className="size-3.5" />
    </span>
  );
}
