/**
 * Meeting polls (#328): the page's address and fragment, the reference a
 * voter's browser keeps, and the pure parts of the pages (the best option,
 * local times to instants).
 */
import type { PollOptionView } from "@/types/poll";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";

/** The slug of `/p/<slug>` (with or without BASE_PATH), or null. */
export function pollSlugFromPath(pathname: string): string | null {
  const m = /\/p\/([A-Za-z0-9_-]{22})\/?$/.exec(pathname);
  return m ? m[1] : null;
}

/** What the fragment carries: a personal link (`#k=`) or an address confirmation (`#c=`). */
export type PollIntent = { kind: "personal" | "confirm"; ref: string } | null;

export function pollIntentFromHash(hash: string): PollIntent {
  const m = /^#?(k|c)=([0-9]{1,18}\.[A-Za-z0-9_-]{43})$/.exec(hash);
  if (!m) return null;
  return { kind: m[1] === "k" ? "personal" : "confirm", ref: m[2] };
}

/** A public API path of a poll. */
export function publicPollApi(slug: string, rest = ""): string {
  return `${BASE}/api/public/poll/${slug}${rest ? `/${rest}` : ""}`;
}

/** The signed-in participant's API path of a poll. */
export function myPollApi(slug: string, rest = ""): string {
  return `${BASE}/api/my-polls/${slug}${rest ? `/${rest}` : ""}`;
}

const KEY = (slug: string) => `rave.poll.${slug}`;

/** The reference this browser keeps for a poll (its edit token, or a personal link opened here). */
export function storedRef(slug: string): string | null {
  try {
    const r = window.localStorage.getItem(KEY(slug));
    return r && /^[0-9]{1,18}\.[A-Za-z0-9_-]{43}$/.test(r) ? r : null;
  } catch {
    return null;
  }
}

/** Keeps (or forgets) the reference; false when the browser's storage refused it. */
export function storeRef(slug: string, ref: string | null): boolean {
  try {
    if (ref) window.localStorage.setItem(KEY(slug), ref);
    else window.localStorage.removeItem(KEY(slug));
    return true;
  } catch {
    // Private windows and blocked storage: the answer stands, only editing it later from here does not.
    return false;
  }
}

/**
 * The fragment's personal link or confirmation taken off the address bar
 * (path and query kept), once it is kept or used: a token left there goes
 * with a shared screen, a bookmark or a copied address.
 */
export function dropPollFragment(): void {
  if (!window.location.hash) return;
  window.history.replaceState(window.history.state, "", window.location.pathname + window.location.search);
}

/**
 * The options most people can make: the most Yes, then the most Yes or If
 * need be, then the earliest. Empty when nobody answered Yes or If need be.
 */
export function bestOptions(options: PollOptionView[]): number[] {
  const score = (o: PollOptionView) => [o.yes, o.yes + o.maybe] as const;
  let best: readonly [number, number] = [0, 0];
  for (const o of options) {
    const s = score(o);
    if (s[0] > best[0] || (s[0] === best[0] && s[1] > best[1])) best = s;
  }
  if (best[1] === 0) return [];
  return options.filter((o) => score(o)[0] === best[0] && score(o)[1] === best[1]).map((o) => o.id);
}

/**
 * The times marked "Best so far" on the poll's page (#343): the best options,
 * once at least two people have answered (one answer alone says little), and
 * only when they are not every time (a mark on all of them picks nothing out).
 */
export function bestSoFar(options: PollOptionView[], answered: number): number[] {
  if (answered < 2) return [];
  const best = bestOptions(options);
  return best.length < options.length ? best : [];
}

/** `YYYY-MM-DDTHH:MM` in the browser's zone as an instant (ISO, UTC), or null. */
export function localToInstant(local: string): string | null {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(local)) return null;
  const d = new Date(local);
  return Number.isNaN(d.getTime()) ? null : d.toISOString();
}

/** An instant as `YYYY-MM-DDTHH:MM` in the browser's zone (what DateTimeField takes). */
export function instantToLocal(iso: string | number): string {
  const d = typeof iso === "number" ? new Date(iso * 1000) : new Date(iso);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}
