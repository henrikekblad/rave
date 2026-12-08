"use client";

import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQuery } from "@tanstack/react-query";
import { apiGet } from "@/lib/api";
import { relayPerson } from "@/lib/relaySenders";

/**
 * The relay addresses the server found in the user's mail (see
 * lib/relaySenders.ts), shared by every circle outside React Query like the
 * sender images (hooks/useSenderImage.ts): one query, in PreferencesLoader,
 * fills a module store, and each row only reads it, so rows add no query
 * observers.
 */
const EMPTY: ReadonlySet<string> = new Set();
let found: ReadonlySet<string> = EMPTY;
const listeners = new Set<() => void>();

/** Replaces the server's relay addresses (lower case); exported for tests. */
export function setRelayAddresses(addresses: readonly string[] | undefined): void {
  const next = addresses && addresses.length > 0 ? new Set(addresses.map((a) => a.toLowerCase())) : EMPTY;
  if (next === found || (next.size === found.size && [...next].every((a) => found.has(a)))) return;
  found = next;
  listeners.forEach((l) => l());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
const read = () => found;

/** Asks the server for the relay addresses (once an hour). Mounted once, in PreferencesLoader. */
export function useRelaySenderSettings(): void {
  const { data } = useQuery({
    queryKey: ["relay-senders"],
    queryFn: ({ signal }) => apiGet<{ addresses: string[] }>("/relay-senders", signal),
    staleTime: 60 * 60_000,
    select: (r) => r.addresses,
  });
  useEffect(() => setRelayAddresses(data), [data]);
}

/**
 * For a relay sender whose display name is a person, the person's name
 * (the circle shows their letter with the service's image as a badge);
 * undefined otherwise.
 */
export function useRelayPerson(name: string | null | undefined, address: string | null | undefined): string | undefined {
  const extra = useSyncExternalStore(subscribe, read, read);
  return useMemo(() => relayPerson(name, address, extra), [name, address, extra]);
}
