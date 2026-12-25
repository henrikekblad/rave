"use client";

import { useRef, useState } from "react";
import { FileKey, Loader2, Shield, Trash2, Upload } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { SettingsSection } from "./SettingsUi";
import { useTranslations } from "@/lib/i18n";
import { formatDate } from "@/lib/i18n/format";
import { cn } from "@/lib/utils";
import { randomUUID } from "@/lib/uuid";
import { useDeleteSmimeIdentity, useSmimeIdentities, useStoreSmimeIdentity } from "@/hooks/useSmime";

const INPUT =
  "rounded-md border border-border bg-background px-3 py-1.5 text-sm focus:border-primary focus:outline-none focus:ring-1 focus:ring-primary disabled:opacity-50";

const IMPORT_ERRORS = {
  "wrong-password": "wrongPassword",
  "legacy-pkcs12": "legacyPkcs12",
  "not-pkcs12": "notPkcs12",
  "no-private-key": "noPrivateKey",
  "no-certificate": "noCertificate",
  "key-mismatch": "keyMismatch",
  "insecure-context": "insecureContext",
} as const;

/** The reason an import failed, as a message key (`settings.smime.errors.*`). */
export function importErrorKey(e: unknown): (typeof IMPORT_ERRORS)[keyof typeof IMPORT_ERRORS] | "failed" {
  const code = e instanceof Error ? e.message : "";
  return IMPORT_ERRORS[code as keyof typeof IMPORT_ERRORS] ?? "failed";
}

/**
 * Your own S/MIME certificates (Settings → Security, `setting-smime-certs`):
 * imported from a PKCS#12 file in the browser, the private key sealed with a
 * passphrase there (`lib/smime/seal`), so the server keeps only what it
 * cannot open. Used to open encrypted S/MIME mail.
 */
export function SmimeCertificatesSection() {
  const t = useTranslations("settings.smime");
  const tc = useTranslations("common");
  const { data: certs, isLoading } = useSmimeIdentities();
  const store = useStoreSmimeIdentity();
  const remove = useDeleteSmimeIdentity();
  const fileInput = useRef<HTMLInputElement>(null);

  const [adding, setAdding] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const [filePassword, setFilePassword] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  // Expired or not, as of when the page was opened.
  const [now] = useState(() => Date.now() / 1000);

  const reset = () => {
    setAdding(false);
    setFile(null);
    setFilePassword("");
    setPassphrase("");
    setConfirm("");
  };

  async function handleImport() {
    if (!file) {
      toast.error(t("chooseFile"));
      return;
    }
    if (passphrase.length < 8) {
      toast.error(t("passphraseTooShort"));
      return;
    }
    if (passphrase !== confirm) {
      toast.error(t("passphrasesDoNotMatch"));
      return;
    }
    setBusy(true);
    try {
      const [{ readPkcs12 }, { sealKey, b64 }] = await Promise.all([import("@/lib/smime/pkcs12"), import("@/lib/smime/seal")]);
      const contents = await readPkcs12(await file.arrayBuffer(), filePassword);
      const sealed = await sealKey(contents.pkcs8, passphrase);
      await store.mutateAsync({
        id: randomUUID(),
        certificate: b64(contents.certificate),
        chain: contents.chain.map(b64),
        private_key_enc: sealed,
      });
      toast.success(t("importedToast"));
      reset();
    } catch (e) {
      const key = importErrorKey(e);
      // A refusal from the server (no address in the certificate) says what it is.
      toast.error(key === "failed" && e instanceof Error && e.message ? t("errors.failedWith", { error: e.message }) : t(`errors.${key}`));
    } finally {
      setBusy(false);
    }
  }

  async function handleDelete(id: string) {
    try {
      await remove.mutateAsync(id);
      toast.success(t("removedToast"));
      setConfirmDelete(null);
    } catch {
      toast.error(t("removeFailed"));
    }
  }

  const list = certs ?? [];

  return (
    <SettingsSection id="setting-smime-certs" title={t("title")} description={t("description")}>
      <div className="flex flex-col gap-3 p-4">
        <div className="flex items-center gap-2">
          <Shield className="size-4 text-muted-foreground" />
          <span className="text-sm font-medium">{t("yourCertificates")}</span>
        </div>
        {isLoading && <p className="text-sm text-muted-foreground">{t("loading")}</p>}
        {!isLoading && list.length === 0 && <p className="py-2 text-sm text-muted-foreground">{t("none")}</p>}
        {list.map((c) => (
          <div key={c.id} data-testid="smime-cert-row">
            <div className="flex items-center justify-between rounded-md border border-border px-3 py-2">
              <div className="flex min-w-0 flex-col gap-0.5">
                <span className="truncate text-sm">{c.emails.join(", ")}</span>
                <span className={cn("text-xs", c.not_after < now ? "text-destructive" : "text-muted-foreground")}>
                  {c.not_after < now
                    ? t("expired", { date: formatDate(c.not_after * 1000) })
                    : t("validUntil", { date: formatDate(c.not_after * 1000) })}
                  {" · "}
                  {c.issuer}
                </span>
                <span className="truncate font-mono text-[11px] text-muted-foreground">{c.fingerprint}</span>
              </div>
              <Button
                variant="destructive"
                size="xs"
                className="ml-2 shrink-0"
                onClick={() => setConfirmDelete(c.id)}
                disabled={remove.isPending && confirmDelete === c.id}
              >
                <Trash2 className="size-3.5" />
                {tc("remove")}
              </Button>
            </div>
            {confirmDelete === c.id && (
              <div className="mt-1 rounded-md bg-destructive/10 p-3">
                <p className="text-sm font-medium text-destructive">{t("removeConfirm")}</p>
                <p className="mt-1 text-xs text-destructive/80">{t("removeWarning")}</p>
                <div className="mt-3 flex gap-2">
                  <Button variant="destructive" size="sm" onClick={() => void handleDelete(c.id)} disabled={remove.isPending}>
                    {remove.isPending && <Loader2 className="size-3.5 animate-spin" />}
                    {tc("remove")}
                  </Button>
                  <Button variant="ghost" size="sm" onClick={() => setConfirmDelete(null)}>
                    {tc("cancel")}
                  </Button>
                </div>
              </div>
            )}
          </div>
        ))}
      </div>

      <div className="p-4">
        {!adding ? (
          <button
            type="button"
            onClick={() => setAdding(true)}
            className="inline-flex items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm font-medium transition-colors hover:bg-accent"
          >
            <Upload className="size-3.5" />
            {t("import")}
          </button>
        ) : (
          <div className="space-y-3">
            <p className="text-xs text-muted-foreground">{t("importHelp")}</p>
            <div className="flex items-center gap-2">
              <input
                ref={fileInput}
                type="file"
                accept=".p12,.pfx,application/x-pkcs12"
                className="hidden"
                aria-label={t("file")}
                data-testid="smime-p12-input"
                onChange={(e) => setFile(e.target.files?.[0] ?? null)}
              />
              <Button variant="outline" size="sm" onClick={() => fileInput.current?.click()} disabled={busy}>
                <FileKey className="size-3.5" />
                {t("chooseFileButton")}
              </Button>
              <span className="truncate text-xs text-muted-foreground">{file?.name ?? t("noFile")}</span>
            </div>
            <div className="flex flex-col gap-1">
              <label className="text-xs font-medium text-muted-foreground" htmlFor="smime-file-password">{t("filePassword")}</label>
              <input id="smime-file-password" type="password" value={filePassword} onChange={(e) => setFilePassword(e.target.value)} disabled={busy} className={INPUT} />
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div className="flex flex-col gap-1">
                <label className="text-xs font-medium text-muted-foreground" htmlFor="smime-passphrase">{t("passphrase")}</label>
                <input
                  id="smime-passphrase"
                  type="password"
                  placeholder={t("passphraseMin")}
                  value={passphrase}
                  onChange={(e) => setPassphrase(e.target.value)}
                  disabled={busy}
                  className={INPUT}
                />
              </div>
              <div className="flex flex-col gap-1">
                <label className="text-xs font-medium text-muted-foreground" htmlFor="smime-passphrase-confirm">{t("confirmPassphrase")}</label>
                <input
                  id="smime-passphrase-confirm"
                  type="password"
                  value={confirm}
                  onChange={(e) => setConfirm(e.target.value)}
                  disabled={busy}
                  className={cn(INPUT, confirm && passphrase !== confirm && "border-destructive")}
                />
              </div>
            </div>
            <p className="text-xs text-muted-foreground">{t("passphraseHelp")}</p>
            <div className="flex gap-2">
              <Button size="sm" onClick={() => void handleImport()} disabled={busy}>
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy ? t("importing") : t("importButton")}
              </Button>
              <Button variant="ghost" size="sm" onClick={reset} disabled={busy}>
                {tc("cancel")}
              </Button>
            </div>
          </div>
        )}
      </div>
    </SettingsSection>
  );
}
