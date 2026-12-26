/**
 * The links of an HTML mail, set up once its iframe has loaded. Like
 * mailImageMenu, this works on the mail's document from Rave's own page (the
 * iframe has `allow-same-origin` but no `allow-scripts`); nothing runs inside
 * the mail.
 */
import { useSubscriptionDialog } from "@/hooks/useCalendarSubscriptions";
import { isWebcalHref } from "@/lib/webcal";

/** Marks a link whose text is one long word (a URL), which may break anywhere. */
export const LONG_LINK_ATTR = "data-rave-long-link";

/** A link text with no space to wrap at that could be wider than a narrow pane. */
export function isUnbrokenLinkText(text: string): boolean {
  return /^\S{25,}$/.test(text.trim());
}

/**
 * Every link of the mail's `body` opens in a new tab without an opener, a
 * long URL as link text may break anywhere, and a webcal: link ("subscribe
 * to this calendar") opens Rave's subscription dialog instead of another app
 * while `subscriptions()` (the server's calendar subscriptions) is on.
 */
export function attachMailLinks(body: HTMLElement, { subscriptions }: { subscriptions: () => boolean }): void {
  body.querySelectorAll("a").forEach((link) => {
    link.setAttribute("target", "_blank");
    link.setAttribute("rel", "noopener noreferrer");
    if (isUnbrokenLinkText(link.textContent ?? "")) link.setAttribute(LONG_LINK_ATTR, "");
  });

  body.addEventListener("click", (ev) => {
    const link = (ev.target as Element | null)?.closest?.("a");
    const href = link?.getAttribute("href");
    if (!subscriptions() || !isWebcalHref(href)) return;
    ev.preventDefault();
    useSubscriptionDialog.getState().openNew(href!.trim());
  });
}
