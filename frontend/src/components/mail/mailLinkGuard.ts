/**
 * Where a mail's links go (#268): the real target shown on hover (a mouse)
 * or a long press (touch), and a question before a suspicious link opens
 * (its text shows another domain, or its host copies a brand or mixes
 * alphabets; see lib/linkCheck). Listens to `root`: the HTML mail's
 * document (from Rave's page, like mailImageMenu; nothing runs in the mail)
 * or the element plain-text mail is shown in.
 */
import type { LinkHost } from "@/types/generated/LinkHost";
import { checkLink, isSuspicious, type LinkVerdict } from "@/lib/linkCheck";
import { LONG_PRESS_MS } from "./mailImageMenu";

/** A touch that moves farther than this is a scroll, not a long press. */
const LONG_PRESS_MOVE_PX = 10;

/** The hint to show: about which link, and where (the window's coordinates, under the link). */
export interface LinkHintState {
  verdict: LinkVerdict;
  at: { x: number; y: number };
  /** From a long press: stays until the next touch. */
  pinned: boolean;
}

export interface LinkGuardOptions {
  /** The hosts the server judged (`link_hosts`), read when a link is used. */
  hosts: () => readonly LinkHost[] | undefined;
  /** Show the hint, or hide it (null). */
  onHint: (hint: LinkHintState | null) => void;
  /** A suspicious link was clicked: ask, and `open` it on yes. */
  onSuspicious: (verdict: LinkVerdict, open: () => void) => void;
  /** Where `root`'s viewport is in the window (an iframe's place); none for the page itself. */
  offset?: () => { x: number; y: number };
}

function linkOf(target: EventTarget | null): HTMLAnchorElement | null {
  const el = target as Element | null;
  if (!el || typeof el.closest !== "function") return null;
  const a = el.closest("a[href]");
  return a as HTMLAnchorElement | null;
}

/** A link whose only content is a picture: a long press on it opens the picture menu instead. */
function pictureOnly(link: HTMLAnchorElement): boolean {
  return !link.textContent?.trim() && link.querySelectorAll("img").length === 1;
}

/** Listens to `root` for the link hint and the question; returns the function that stops. */
export function attachLinkGuard(root: Document | HTMLElement, opts: LinkGuardOptions): () => void {
  const off: (() => void)[] = [];
  const listen = <K extends keyof DocumentEventMap>(type: K, fn: (e: DocumentEventMap[K]) => void, o?: AddEventListenerOptions) => {
    root.addEventListener(type, fn as EventListener, o);
    off.push(() => root.removeEventListener(type, fn as EventListener, o));
  };
  const verdictOf = (link: HTMLAnchorElement) => checkLink(link.getAttribute("href") ?? "", link.textContent ?? "", opts.hosts());
  const place = (link: HTMLAnchorElement) => {
    const r = link.getBoundingClientRect();
    const o = opts.offset?.() ?? { x: 0, y: 0 };
    return { x: o.x + r.left, y: o.y + r.bottom + 4 };
  };

  let hovered: HTMLAnchorElement | null = null;
  let pinned = false;
  listen("mouseover", (e) => {
    const link = linkOf(e.target);
    if (link === hovered || pinned) return;
    hovered = link;
    const verdict = link && verdictOf(link);
    opts.onHint(link && verdict ? { verdict, at: place(link), pinned: false } : null);
  });
  listen("mouseout", (e) => {
    // The mail's nodes are of the iframe's window: no `instanceof Node` here.
    const to = e.relatedTarget as Node | null;
    if (!hovered || pinned || (to && typeof to.nodeType === "number" && hovered.contains(to))) return;
    hovered = null;
    opts.onHint(null);
  });

  // A long press shows the hint until the next touch.
  let press: { x: number; y: number; timer: ReturnType<typeof setTimeout> } | null = null;
  let pressed = false;
  const cancel = () => {
    if (press) clearTimeout(press.timer);
    press = null;
  };
  listen(
    "touchstart",
    (e) => {
      cancel();
      pressed = false;
      if (pinned) {
        pinned = false;
        opts.onHint(null);
      }
      const link = e.touches.length === 1 ? linkOf(e.target) : null;
      if (!link || pictureOnly(link)) return;
      const t = e.touches[0];
      press = {
        x: t.clientX,
        y: t.clientY,
        timer: setTimeout(() => {
          press = null;
          const verdict = verdictOf(link);
          if (!verdict) return;
          pressed = pinned = true;
          opts.onHint({ verdict, at: place(link), pinned: true });
        }, LONG_PRESS_MS),
      };
    },
    { passive: true },
  );
  listen(
    "touchmove",
    (e) => {
      const t = e.touches[0];
      if (!press || !t || e.touches.length !== 1 || Math.hypot(t.clientX - press.x, t.clientY - press.y) > LONG_PRESS_MOVE_PX) cancel();
    },
    { passive: true },
  );
  listen("touchend", cancel, { passive: true });
  listen("touchcancel", cancel, { passive: true });
  // The browser's own menu after a long press on a link (Android) would show the proxy's address.
  listen("contextmenu", (e) => {
    if (pinned && linkOf(e.target)) e.preventDefault();
  });

  // A click (or middle click) on a suspicious link asks first; the tap a
  // long press ends in opens nothing.
  const onClick = (e: MouseEvent) => {
    const link = linkOf(e.target);
    if (!link) return;
    if (pressed) {
      pressed = false;
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (e.type === "auxclick" && e.button !== 1) return;
    const verdict = verdictOf(link);
    if (!verdict || !isSuspicious(verdict)) return;
    e.preventDefault();
    e.stopPropagation();
    const href = link.href;
    opts.onSuspicious(verdict, () => window.open(href, "_blank", "noopener,noreferrer"));
  };
  listen("click", onClick, { capture: true });
  listen("auxclick", onClick, { capture: true });

  return () => {
    cancel();
    off.forEach((f) => f());
  };
}
