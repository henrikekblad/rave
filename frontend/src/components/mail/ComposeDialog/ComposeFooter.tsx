"use client";

import { FileText, Code, FolderOpen, Loader2, Lock, LockOpen, Paperclip, PenLine, Save, ShieldCheck } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { useComposeStore } from "@/stores/useComposeStore";
import { DemoLocked, LOCKED_CLASS } from "@/components/shared/DemoLocked";
import { AttachFromFilesDialog } from "@/components/files/AttachFromFilesDialog";
import { FollowUpMenu } from "./FollowUpMenu";
import { SendButton } from "./SendButton";
import type { ComposeAttachments } from "./useComposeAttachments";

/**
 * The buttons under the text: Send (and later), follow-up, attach, save,
 * rich or plain text, signature, OpenPGP, and Discard. On phones a row that
 * scrolls sideways (no bar), so Discard and the buttons before it stay
 * reachable on narrow screens instead of being cut off.
 */
export function ComposeFooter({
  demo,
  attach,
  sending,
  onSend,
  saving,
  onSaveDraft,
  draftSaved,
  toggleHtml,
  toggleSignature,
  hasPgpKeys,
  onDiscard,
}: {
  demo: boolean;
  attach: ComposeAttachments;
  sending: boolean;
  onSend: (at?: Date) => void;
  saving: boolean;
  onSaveDraft: () => void;
  draftSaved: boolean;
  toggleHtml: () => void;
  toggleSignature: () => void;
  hasPgpKeys: boolean;
  onDiscard: () => void;
}) {
  const t = useTranslations("compose");
  const tc = useTranslations("common");
  const { to, cc, bcc, isHtml, signatureEnabled, pgpMode, setPgpMode, pgpInline, setPgpInline, followUpDays, setFollowUpDays } =
    useComposeStore();
  const {
    attachmentsBusy,
    fileInputRef,
    handleAttachFiles,
    handleFileSelected,
    filesOn,
    linksOn,
    pickingFromFiles,
    setPickingFromFiles,
    fetchingFromFiles,
    attachFromFiles,
    attachFromImmich,
    insertLinks,
  } = attach;
  const sendDisabled = sending || attachmentsBusy || (!to.trim() && !cc.trim() && !bcc.trim());
  return (
    <div
      data-testid="compose-footer"
      className="flex items-center justify-between gap-2 border-t border-border px-4 py-3 max-md:overflow-x-auto max-md:overscroll-x-contain max-md:[scrollbar-width:none] max-md:[&::-webkit-scrollbar]:hidden [&>*]:shrink-0"
    >
      <div className="flex items-center gap-2">
        <SendButton disabled={sendDisabled} sending={sending} onSend={onSend} />
        <FollowUpMenu days={followUpDays} onChange={setFollowUpDays} />
        {demo ? (
        <DemoLocked reason="lockedUploads" note="popover" side="top" align="start">
          {(locked) => (
            <button
              type="button"
              aria-label={t("attachFiles")}
              className={cn("rounded-lg p-2 text-muted-foreground", LOCKED_CLASS)}
              {...locked}
            >
              <Paperclip className="size-4" />
            </button>
          )}
        </DemoLocked>
        ) : (
        <>
        <button
          onClick={handleAttachFiles}
          disabled={attachmentsBusy}
          className="rounded-lg p-2 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
          title={t("attachFiles")}
        >
          {attachmentsBusy ? (
            <Loader2 className="size-4 animate-spin" />
          ) : (
            <Paperclip className="size-4" />
          )}
        </button>
        {filesOn && (
          <button
            type="button"
            onClick={() => setPickingFromFiles(true)}
            disabled={attachmentsBusy || fetchingFromFiles}
            className="rounded-lg p-2 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
            title={t("attachFromFiles")}
            aria-label={t("attachFromFiles")}
            data-testid="compose-attach-from-files"
          >
            {fetchingFromFiles ? <Loader2 className="size-4 animate-spin" /> : <FolderOpen className="size-4" />}
          </button>
        )}
        </>
        )}
        {pickingFromFiles && (
          <AttachFromFilesDialog
            onAttach={(f) => void attachFromFiles(f)}
            onAttachImmich={(a) => void attachFromImmich(a)}
            onInsertLinks={linksOn && !demo ? (f) => void insertLinks(f) : undefined}
            onClose={() => setPickingFromFiles(false)}
          />
        )}
        <button
          onClick={onSaveDraft}
          disabled={saving}
          className="rounded-lg p-2 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
          title={t("saveDraft")}
        >
          {saving ? (
            <Loader2 className="size-4 animate-spin" />
          ) : (
            <Save className="size-4" />
          )}
        </button>
        <button
          onClick={toggleHtml}
          className={cn(
            "rounded-lg p-2 hover:bg-accent hover:text-foreground",
            isHtml ? "text-muted-foreground" : "text-primary"
          )}
          title={isHtml ? t("switchToPlain") : t("switchToRich")}
        >
          {isHtml ? (
            <FileText className="size-4" />
          ) : (
            <Code className="size-4" />
          )}
        </button>
        <button
          onClick={toggleSignature}
          className={cn(
            "rounded-lg p-2 hover:bg-accent hover:text-foreground",
            signatureEnabled ? "text-primary" : "text-muted-foreground"
          )}
          title={signatureEnabled ? t("removeSignature") : t("addSignature")}
        >
          <PenLine className="size-4" />
        </button>
        {hasPgpKeys && (
          <button
            type="button"
            onClick={() => setPgpMode(pgpMode === "off" ? "sign" : pgpMode === "sign" ? "encrypt" : "off")}
            className={cn(
              "rounded-lg p-2 hover:bg-accent hover:text-foreground",
              pgpMode === "off" ? "text-muted-foreground" : "text-primary"
            )}
            title={t("pgpMode", { mode: pgpMode })}
          >
            {pgpMode === "encrypt" ? (
              <Lock className="size-4" />
            ) : pgpMode === "sign" ? (
              <ShieldCheck className="size-4" />
            ) : (
              <LockOpen className="size-4" />
            )}
          </button>
        )}
        {hasPgpKeys && pgpMode !== "off" && (
          // PGP/MIME (default) or inline PGP, for this message.
          <button
            type="button"
            onClick={() => setPgpInline(!pgpInline)}
            aria-pressed={pgpInline}
            data-testid="compose-pgp-format"
            className="rounded-lg px-2 py-1 text-xs font-medium text-primary hover:bg-accent"
            title={t("pgpFormatHint", { format: pgpInline ? "inline" : "mime" })}
          >
            {t("pgpFormat", { format: pgpInline ? "inline" : "mime" })}
          </button>
        )}
        <input
          ref={fileInputRef}
          type="file"
          multiple
          className="hidden"
          onChange={handleFileSelected}
        />
      </div>
      <div className="flex items-center gap-2">
        {draftSaved && (
          <span className="text-xs text-muted-foreground">
            {t("draftSaved")}
          </span>
        )}
        <button
          onClick={onDiscard}
          className="rounded-lg px-3 py-2 text-sm text-muted-foreground hover:bg-accent hover:text-foreground max-md:hidden"
        >
          {tc("discard")}
        </button>
      </div>
    </div>
  );
}
