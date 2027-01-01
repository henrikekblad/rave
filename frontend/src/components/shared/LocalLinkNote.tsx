"use client";

import { Info } from "lucide-react";
import { useServerCapability } from "@/hooks/usePgp";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";

export const LOCAL_LINK_DOCS_URL = "https://rave.sensnology.se/docs/remote-access#links-for-people-outside";

/**
 * Which links: `calendar` booking pages, meeting polls and share links (on
 * Rave's public address, with CALENDAR_PUBLIC_PAGES on: off, their dialogs
 * say so themselves); `files` Files' public links; `external` the
 * invitations to people outside Rave (FILES_EXTERNAL_URL, else Rave's address).
 */
export type LocalLinkKind = "calendar" | "files" | "external";

/** Whether the server says the links of this kind are on an address that looks internal. */
export function useLocalLinks(kind: LocalLinkKind): boolean {
  const local = useServerCapability("public_links_local", false);
  const externalLocal = useServerCapability("files_external_links_local", false);
  const calendar = useServerCapability("calendar_public_pages", false);
  const files = useServerCapability("files_public_links", false);
  if (kind === "external") return externalLocal;
  return local && (kind === "calendar" ? calendar : files);
}

/**
 * Where a link for someone outside is made or shown: a note that they cannot
 * open it, when Rave's address looks internal (the server's
 * `public_links_local`: an IP address of a private range, `localhost`, a
 * single-label name or `.lan`, `.local`, `.home`, `.internal`...). That is a
 * home server reached only on the LAN or over a VPN; Rave cannot tell
 * whether it is also reachable from outside, so only these obvious cases.
 */
export function LocalLinkNote({ kind, className }: { kind: LocalLinkKind; className?: string }) {
  const t = useTranslations("sharing.localLink");
  const local = useLocalLinks(kind);
  if (!local) return null;
  return (
    <p className={cn("flex items-start gap-1.5 rounded-md bg-muted/50 px-3 py-2 text-xs text-muted-foreground", className)} data-testid="local-link-note">
      <Info className="mt-px size-3.5 shrink-0" aria-hidden />
      <span>
        {t.rich(kind === "external" ? "external" : "note", {
          link: (chunks) => (
            <a href={LOCAL_LINK_DOCS_URL} target="_blank" rel="noopener noreferrer" className="underline">
              {chunks}
            </a>
          ),
        })}
      </span>
    </p>
  );
}
