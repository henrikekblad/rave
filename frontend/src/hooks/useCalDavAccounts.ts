"use client";

import { create } from "zustand";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { useServerCapability } from "@/hooks/usePgp";

/** A calendar of a CalDAV account (its events are `cal:<id>:...`). */
export interface CalDavCalendar {
  id: number;
  name: string;
  color: string;
  visible: boolean;
  reminder_minutes: number | null;
  events: number;
  /** The server lets you change it: its events can be created, changed and deleted in Rave. */
  can_write: boolean;
}

/** An address book of an account (CardDAV). */
export interface CardDavBook {
  id: number;
  name: string;
  /** The server lets you change it: contacts are created, changed and deleted from Rave. */
  can_write: boolean;
  contacts: number;
  /** Synced (off: listed only, its contacts not in Rave). */
  enabled: boolean;
}

/** The account's Contacts switch and how its address books last synced. */
export interface CardDavState {
  enabled: boolean;
  status: "ok" | "error" | "pending" | null;
  error: string | null;
  error_detail: string | null;
  last_ok_at: number | null;
  books: CardDavBook[];
}

/** A calendar & contacts account (CalDAV/CardDAV; backend calendar/caldav_accounts.rs). */
export interface CalDavAccount {
  id: number;
  name: string;
  username: string;
  /** The server's host; the URL and password are never sent back. */
  host: string;
  preset: string | null;
  status: "ok" | "error" | "pending" | "needs_auth";
  last_ok_at: number | null;
  last_attempt_at: number | null;
  /** A fetch error code (see `caldavError`). */
  error: string | null;
  error_detail: string | null;
  /** `skipped:<n>`, `unknown_zone:<tzid>`, `truncated`, comma-separated. */
  warning: string | null;
  refresh_minutes: number;
  next_sync_at: number;
  refreshing: boolean;
  /** The Calendars switch: off, only the address books are used. */
  calendars_enabled: boolean;
  calendars: CalDavCalendar[];
  contacts: CardDavState;
}

export interface CalDavResponse {
  /** The server syncs CalDAV accounts (off in the demo). */
  available: boolean;
  accounts: CalDavAccount[];
  refresh_choices?: number[];
  default_refresh_minutes?: number;
}

export interface CalDavAddInput {
  url: string;
  username: string;
  password: string;
  name?: string;
  preset?: string;
  refresh_minutes?: number;
  /** Sync the calendars (CalDAV) and/or the address books (CardDAV); at least one. */
  calendars?: boolean;
  contacts?: boolean;
}

/** Providers offered when adding, with what the user has to know. */
export type CalDavPreset = "icloud" | "fastmail" | "nextcloud" | "radicale" | "other";

export const CALDAV_PRESETS: { id: CalDavPreset; url?: string; passwordHelp?: string }[] = [
  { id: "icloud", url: "https://caldav.icloud.com", passwordHelp: "https://account.apple.com/account/manage" },
  { id: "fastmail", url: "https://caldav.fastmail.com/dav/" },
  { id: "nextcloud" },
  { id: "radicale" },
  { id: "other" },
];

/** A Nextcloud server's CalDAV address from what the user typed (a host or a URL). */
export function nextcloudUrl(input: string): string {
  const raw = input.trim().replace(/\/+$/, "");
  if (!raw) return "";
  if (/\/remote\.php\/dav$/i.test(raw)) return raw;
  const withScheme = /^https?:\/\//i.test(raw) ? raw : `https://${raw}`;
  return `${withScheme}/remote.php/dav`;
}

export const CALDAV_REFRESH_CHOICES = [15, 30, 60, 180, 360, 1440];

const KEY = ["calendar-caldav"];

/** The accounts; polled while one syncs for the first time. */
export function useCalDavAccounts() {
  const enabled = useServerCapability("calendar_caldav", false);
  return useQuery({
    queryKey: KEY,
    queryFn: () => apiGet<CalDavResponse>("/calendar/caldav"),
    enabled,
    refetchInterval: (q) =>
      q.state.data?.accounts.some((a) => a.status === "pending" || a.refreshing || a.contacts?.status === "pending") ? 3000 : false,
  });
}

function useRefresh() {
  const qc = useQueryClient();
  return () => {
    void qc.invalidateQueries({ queryKey: KEY });
    void qc.invalidateQueries({ queryKey: ["calendar-events"] });
    void qc.invalidateQueries({ queryKey: ["contacts"] });
    void qc.invalidateQueries({ queryKey: ["contact-books"] });
    void qc.invalidateQueries({ queryKey: ["contacts-all-for-autocomplete"] });
  };
}

export function useAddCalDav() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: (body: CalDavAddInput) => apiPost<CalDavAccount>("/calendar/caldav", { ...body }),
    onSuccess: refresh,
  });
}

export function useProbeCalDav() {
  return useMutation({
    mutationFn: (email: string) => apiPost<{ url: string | null; how: string | null }>("/calendar/caldav/probe", { email }),
  });
}

export function useUpdateCalDav() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ id, ...body }: { id: number; name?: string; refresh_minutes?: number; username?: string; password?: string }) =>
      apiPut<CalDavAccount>(`/calendar/caldav/${id}`, { ...body }),
    onSuccess: refresh,
  });
}

export function useUpdateCalDavCalendar() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({
      account,
      calendar,
      ...body
    }: {
      account: number;
      calendar: number;
      visible?: boolean;
      color?: string;
      reminder_minutes?: number | null;
    }) => apiPut<CalDavAccount>(`/calendar/caldav/${account}/calendars/${calendar}`, { ...body }),
    onSuccess: refresh,
  });
}

/** Turn an account's address books on (found first) or off (its contacts leave Rave). */
export function useCalDavContacts() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ id, enabled }: { id: number; enabled: boolean }) => apiPut<CalDavAccount>(`/calendar/caldav/${id}/contacts`, { enabled }),
    onSettled: refresh,
  });
}

/** Turn one address book of an account on (synced now) or off (its contacts leave Rave). */
export function useCalDavBook() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ id, book, enabled }: { id: number; book: number; enabled: boolean }) =>
      apiPut<CalDavAccount>(`/calendar/caldav/${id}/books/${book}`, { enabled }),
    onSettled: refresh,
  });
}

/** Turn an account's calendars on (found first) or off (they leave Rave). */
export function useCalDavCalendarsSwitch() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ id, enabled }: { id: number; enabled: boolean }) => apiPut<CalDavAccount>(`/calendar/caldav/${id}/calendars`, { enabled }),
    onSettled: refresh,
  });
}

export function useRemoveCalDav() {
  const refresh = useRefresh();
  return useMutation({ mutationFn: (id: number) => apiDelete(`/calendar/caldav/${id}`), onSuccess: refresh });
}

export function useRefreshCalDav() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: (id: number) => apiPost<CalDavAccount>(`/calendar/caldav/${id}/refresh`, {}),
    onSettled: refresh,
  });
}

/** The account and calendar an event (`cal:<calendar>:...`) comes from. */
export function caldavOrigin(accounts: CalDavAccount[] | undefined, calendarId: number | null) {
  if (calendarId == null) return null;
  for (const a of accounts ?? []) {
    const c = a.calendars.find((c) => c.id === calendarId);
    if (c) return { account: a.name, calendar: c.name };
  }
  return null;
}

/** The add dialog. */
interface CalDavDialogState {
  open: boolean;
  openNew: () => void;
  close: () => void;
}

export const useCalDavDialog = create<CalDavDialogState>((set) => ({
  open: false,
  openNew: () => set({ open: true }),
  close: () => set({ open: false }),
}));
