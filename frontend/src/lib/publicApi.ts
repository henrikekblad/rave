/**
 * Requests of the pages people open without an account (booking pages,
 * meeting polls): JSON with the CSRF header on writes, and the signed-in
 * account of this browser, when there is one, for the same page as a user
 * of this Rave.
 */
import { ApiRequestError, type ApiErrorBody } from "@/lib/apiErrors";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";

/**
 * A JSON request of the page: `account` makes it the signed-in user's (the
 * app's session). `keepalive` lets it finish after the page is closed (the
 * browser allows 64 KB of such bodies in flight).
 */
export async function publicCall<T>(method: string, url: string, body?: unknown, account?: string | null, opts?: { keepalive?: boolean }): Promise<T> {
  const res = await fetch(url, {
    method,
    credentials: "same-origin",
    cache: "no-store",
    ...(opts?.keepalive ? { keepalive: true } : {}),
    headers: {
      ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
      ...(method !== "GET" ? { "X-Requested-With": "XMLHttpRequest" } : {}),
      ...(account ? { "X-Active-Account": account } : {}),
    },
    ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
  });
  if (!res.ok) {
    const b = (await res.json().catch(() => ({}))) as { error?: ApiErrorBody };
    throw new ApiRequestError(b.error ?? {}, res.status);
  }
  return (await res.json()) as T;
}

/** The signed-in account of this browser on this Rave, if any (its id for `X-Active-Account`). */
export async function signedInAccount(): Promise<string | null> {
  try {
    const res = await fetch(`${BASE}/api/auth/accounts`, { credentials: "same-origin", cache: "no-store" });
    if (!res.ok) return null;
    const data = (await res.json()) as { accounts?: { id: string; external?: boolean }[] };
    return data.accounts?.find((a) => !a.external)?.id ?? null;
  } catch {
    return null;
  }
}
