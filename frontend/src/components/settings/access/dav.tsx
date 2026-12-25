"use client";

import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useAuthStore } from "@/stores/useAuthStore";
import { useTranslations } from "@/lib/i18n";
import { copyText } from "@/lib/clipboard";
import { useServerCapability } from "@/hooks/usePgp";

/** The WebDAV address of My files on this server. */
export function webdavUrl(): string {
  const origin = typeof window === "undefined" ? "" : window.location.origin;
  return `${origin}${process.env.NEXT_PUBLIC_BASE_PATH || ""}/dav/files/`;
}

/** The same address with the scheme a Linux file manager wants (GNOME: davs, KDE: webdavs). */
export function webdavUrlFor(scheme: "davs" | "webdavs"): string {
  return webdavUrl().replace(/^https:/, `${scheme}:`).replace(/^http:/, scheme === "davs" ? "dav:" : "webdav:");
}

/** The CalDAV and CardDAV address of this server: clients find the user's calendars and address books from it. */
export function caldavUrl(): string {
  const origin = typeof window === "undefined" ? "" : window.location.origin;
  return `${origin}${process.env.NEXT_PUBLIC_BASE_PATH || ""}/dav/`;
}

/** This server's address, for programs that read the unread count (`/api/badge` below it). */
export function raveUrl(): string {
  const origin = typeof window === "undefined" ? "" : window.location.origin;
  return `${origin}${process.env.NEXT_PUBLIC_BASE_PATH || ""}`;
}

/** A Linux desktop, where GNOME Files and Dolphin want their own scheme. */
function isLinuxDesktop(): boolean {
  if (typeof navigator === "undefined") return false;
  const ua = navigator.userAgent;
  return /Linux|X11|CrOS/.test(ua) && !/Android/.test(ua);
}

/** The signed-in mailbox's login: the user name WebDAV and CalDAV clients sign in with. */
export function useLogin(): string {
  return useAuthStore((s) => s.accounts.find((a) => a.id === s.activeAccountId)?.email ?? "");
}

/** A value with a copy button. */
export function CopyField({ label, value, testId }: { label: string; value: string; testId?: string }) {
  const tc = useTranslations("common");
  const [copied, setCopied] = useState(false);
  return (
    <div className="space-y-1">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="flex items-center gap-2">
        <code data-testid={testId} className="min-w-0 flex-1 select-all break-all rounded-md border border-border bg-muted px-3 py-2 font-mono text-sm">
          {value}
        </code>
        <Button
          variant="outline"
          size="sm"
          aria-label={`${tc("copy")}: ${label}`}
          onClick={async () => {
            if (await copyText(value)) setCopied(true);
          }}
        >
          {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
          {copied ? tc("copied") : tc("copy")}
        </Button>
      </div>
    </div>
  );
}

/** How to open My files as a drive: the address (and the Linux file managers' own), the user name. */
export function WebdavHowTo({ login }: { login?: string }) {
  const t = useTranslations("settings.webdav");
  const own = useLogin();
  return (
    <div className="space-y-3">
      <CopyField label={t("address")} value={webdavUrl()} testId="webdav-url" />
      {isLinuxDesktop() && (
        <>
          <CopyField label={t("addressGnome")} value={webdavUrlFor("davs")} testId="webdav-url-gnome" />
          <CopyField label={t("addressKde")} value={webdavUrlFor("webdavs")} testId="webdav-url-kde" />
        </>
      )}
      <CopyField label={t("userName")} value={login || own} />
      <p className="text-xs text-muted-foreground">{t("howTo")}</p>
    </div>
  );
}

/** How to sync calendars and contacts on a phone: the address, the user name, the steps per app (for what this server offers). */
export function CaldavHowTo({ login }: { login?: string }) {
  const t = useTranslations("settings.caldav");
  const own = useLogin();
  const calendars = useServerCapability("calendar_dav", false);
  const contacts = useServerCapability("contacts_dav", false);
  return (
    <div className="space-y-3">
      <CopyField label={t("address")} value={caldavUrl()} testId="caldav-url" />
      <CopyField label={t("userName")} value={login || own} />
      <ul className="list-disc space-y-1 pl-5 text-xs text-muted-foreground">
        <li>{t("howToDavx")}</li>
        {calendars && <li>{t("howToApple")}</li>}
        {contacts && <li>{t("howToAppleContacts")}</li>}
        {calendars && <li>{t("howToThunderbird")}</li>}
        {contacts && <li>{t("howToThunderbirdContacts")}</li>}
      </ul>
      {calendars && <p className="text-xs text-muted-foreground">{t("whatSyncs")}</p>}
      {contacts && <p className="text-xs text-muted-foreground">{t("whatSyncsContacts")}</p>}
    </div>
  );
}
