"use client";

import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "radix-ui";
import { AnimatePresence } from "framer-motion";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { useComposeStore } from "@/stores/useComposeStore";
import { useServerCapability } from "@/hooks/usePgp";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import { isTextEntry } from "@/hooks/useSoftKeyboardOpen";
import { createFadeSlideVariants, createScaleFadeVariants } from "@/lib/motion/variants";
import {
  DiscardAlertDialog,
  AttachmentPreviewDialog,
  AttachmentReminderDialog,
  PgpPassphraseDialog,
  MissingKeysDialog,
} from "./ComposeDialog/index";
import { useComposeKeys } from "./ComposeDialog/useComposeKeys";
import { useComposeWindow } from "./ComposeDialog/useComposeWindow";
import { useComposeSignature } from "./ComposeDialog/useComposeSignature";
import { useComposeAttachments } from "./ComposeDialog/useComposeAttachments";
import { useComposeDraft } from "./ComposeDialog/useComposeDraft";
import { useComposeSend } from "./ComposeDialog/useComposeSend";
import { useComposePgp, usePgpAvailable } from "./ComposeDialog/useComposePgp";
import { AttachmentChips, DropOverlay } from "./ComposeDialog/ComposeAttachments";
import { ComposeHeader } from "./ComposeDialog/ComposeHeader";
import { ComposeFields } from "./ComposeDialog/ComposeFields";
import { ComposeBody, ComposeQuote } from "./ComposeDialog/ComposeBody";
import { ComposeFooter } from "./ComposeDialog/ComposeFooter";
import { ComposeReplyPresence } from "./SharedConversation";
import { useTranslations } from "@/lib/i18n";

/**
 * Compose: the window (or sheet, or pane) a message is written in. Its parts
 * are in ComposeDialog/: the hooks hold what it does (useComposeDraft,
 * useComposeSend, useComposePgp, useComposeAttachments, useComposeSignature,
 * useComposeWindow), the components what it shows.
 */
export function ComposeDialog() {
  const { isOpen, mode, inReplyTo, draftId, attachments, isHtml, pgpMode, pgpInline } = useComposeStore();
  const t = useTranslations("compose");

  // The public demo refuses uploads: attach and inline images are shown
  // disabled with why (a drop still reaches the server, which says no).
  const demo = useServerCapability("demo", false);
  const { pgpKeys, hasPgpKeys } = usePgpAvailable();
  const attach = useComposeAttachments();
  const {
    uploadPending,
    pruneRemovedInlineImages,
    imageSources,
    handleImageUpload,
    handleRemoveAttachment,
    previewAttachment,
    setPreviewAttId,
    isDragging,
    dropHandlers,
  } = attach;
  // The quote's fold lives here, not in ComposeQuote, so it stays as it was when compose opens again.
  const [quoteExpanded, setQuoteExpanded] = useState(false);
  const win = useComposeWindow(isOpen);
  const { isMobile, expanded, setExpanded, attachWindow, floating, paneRect, pane, windowed } = win;
  const toInputRef = useRef<HTMLInputElement>(null);
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const overlayMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const contentMotionProps = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);

  const { identities, changeIdentity, toggleSignature, toggleHtml } = useComposeSignature();

  // Auto-focus: body editor for replies/forwards (To is pre-filled), To field for new messages
  useEffect(() => {
    if (isOpen) {
      const rafId = requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          if (mode === "reply" || mode === "forward") {
            const editor = document.querySelector<HTMLElement>(
              "[data-compose-body] .ProseMirror, [data-compose-body] textarea"
            );
            editor?.focus();
          } else {
            toInputRef.current?.focus();
          }
        });
      });
      return () => cancelAnimationFrame(rafId);
    }
  }, [isOpen, mode]);

  const {
    saveDraftMutation,
    draftPgp,
    saveDraft,
    draftSaved,
    saveError,
    unsaved,
    handleSaveAndClose,
    handleDiscard,
    confirmDiscard,
    showDiscardAlert,
    setShowDiscardAlert,
  } = useComposeDraft({ pruneRemovedInlineImages });

  const {
    doSend,
    handleSend,
    sending,
    passphraseOpen,
    setPassphraseOpen,
    attachmentReminderOpen,
    cancelAttachmentReminder,
    confirmAttachmentReminder,
  } = useComposeSend({ saveDraftMutation, draftPgp, pruneRemovedInlineImages, uploadPending, hasPgpKeys });
  const { pgpSending, handlePgpSend, missingKeysPending, setMissingKeysPending, handleMissingKeysConfirm } =
    useComposePgp({ pgpKeys, identities, doSend, setPassphraseOpen });

  const sendNow = useCallback(() => handleSend(), [handleSend]);
  const saveNow = useCallback(() => saveDraft(true), [saveDraft]);
  const handleKeyDown = useComposeKeys({ onSend: sendNow, onSave: saveNow });

  return (
    <>
      {/* A reply to a shared mailbox's message: the other members see it being written. */}
      <ComposeReplyPresence open={isOpen} inReplyTo={inReplyTo} />
      <Dialog.Root
        open={isOpen}
        modal={isMobile}
        onOpenChange={(open) => {
          if (!open) {
            handleSaveAndClose();
          }
        }}
      >
        <Dialog.Portal forceMount>
          <AnimatePresence>
            {isOpen ? (
              <Fragment key="compose-dialog-open">
                {/* Only show scrim when expanded - collapsed bottom sheet has no overlay */}
                {isMobile && expanded && (
                  <Dialog.Overlay forceMount asChild>
                    <AnimatedDiv
                      data-testid="compose-dialog-overlay-transition"
                      variants={overlayMotionProps}
                      initial="initial"
                      animate="animate"
                      exit="exit"
                      className="fixed inset-0 z-40 bg-black/40"
                    />
                  </Dialog.Overlay>
                )}
                <Dialog.Content
                  forceMount
                  asChild
                  onOpenAutoFocus={(e) => e.preventDefault()}
                  // On the desktop the rest of the app stays usable: clicks and
                  // focus elsewhere do not close the window.
                  onInteractOutside={(e) => { if (!isMobile) e.preventDefault(); }}
                  // Esc closes the window only while you are in it.
                  onEscapeKeyDown={(e) => {
                    const win = document.querySelector('[data-testid="compose-dialog-content-transition"]');
                    if (!isMobile && !win?.contains(document.activeElement)) e.preventDefault();
                  }}
                >
                  <AnimatedDiv
                    data-testid="compose-dialog-content-transition"
                    ref={attachWindow}
                    variants={contentMotionProps}
                    initial="initial"
                    animate="animate"
                    exit="exit"
                    className={cn(
                      "fixed z-50 flex flex-col overflow-hidden border border-border bg-background shadow-2xl",
                      isMobile
                        ? expanded
                          ? "inset-0 rounded-none"
                          : "inset-x-0 bottom-0 rounded-t-xl max-h-[45dvh]"
                        : pane
                          ? "rounded-none border-y-0 border-r-0 shadow-none"
                          : expanded
                            ? "inset-4 rounded-xl sm:left-14"
                            : "rounded-xl"
                    )}
                    data-placement={isMobile ? (expanded ? "full" : "sheet") : pane ? "pane" : expanded ? "full" : "window"}
                    style={
                      isMobile
                        ? { paddingBottom: "env(safe-area-inset-bottom)" }
                        : pane
                          ? { left: paneRect!.left, top: paneRect!.top, width: paneRect!.width, height: paneRect!.height }
                          : windowed
                            ? floating.style
                            : undefined
                    }
                    // Phones: typing in the half-height sheet left no room once the
                    // keyboard was up (the window shrinks to above it in the app, the
                    // sheet with it): the body went to nothing and the footer was cut
                    // off. A field taking focus opens compose full screen; the
                    // collapse button still makes it a sheet again (#104).
                    onFocus={
                      isMobile && !expanded
                        ? (e) => {
                            if (isTextEntry(e.target as Element)) setExpanded(true);
                          }
                        : undefined
                    }
                    onKeyDown={handleKeyDown}
                    {...dropHandlers}
                  >
            {/* Drop overlay */}
            {isDragging && <DropOverlay />}

            {/* Mobile drag handle */}
            {isMobile && !expanded && (
              <div className="flex justify-center pb-1 pt-2">
                <div className="h-1 w-8 rounded-full bg-border" />
              </div>
            )}

            {windowed && floating.resizeHandle}

            {/* Header (drag it to move the window on the desktop) */}
            <ComposeHeader mode={mode} win={win} saveError={saveError} unsaved={unsaved} onDiscard={handleDiscard} />

            {/* Fields */}
            <ComposeFields identities={identities} onIdentityChange={changeIdentity} toInputRef={toInputRef} />

            {/* Attachments */}
            <AttachmentChips attachments={attachments} onPreview={setPreviewAttId} onRemove={handleRemoveAttachment} />

            {/* Body */}
            <ComposeBody demo={demo} imageSources={imageSources} onImageUpload={handleImageUpload} />

            {/* Collapsed quoted content for replies - sits inside the body area */}
            <ComposeQuote expanded={quoteExpanded} setExpanded={setQuoteExpanded} />

            {hasPgpKeys && pgpMode !== "off" && pgpInline && (
              <p
                data-testid="compose-pgp-inline-notice"
                className="border-t border-border px-4 py-2 text-xs text-muted-foreground"
              >
                {t("pgpInlineNotice", { mode: pgpMode, html: isHtml ? "yes" : "no" })}
              </p>
            )}

            <ComposeFooter
              demo={demo}
              attach={attach}
              sending={sending}
              onSend={handleSend}
              saving={saveDraftMutation.isPending}
              onSaveDraft={saveNow}
              draftSaved={draftSaved}
              toggleHtml={toggleHtml}
              toggleSignature={toggleSignature}
              hasPgpKeys={hasPgpKeys}
              onDiscard={handleDiscard}
            />
                  </AnimatedDiv>
                </Dialog.Content>
              </Fragment>
            ) : null}
          </AnimatePresence>
        </Dialog.Portal>
      </Dialog.Root>

      <DiscardAlertDialog
        open={showDiscardAlert}
        onOpenChange={setShowDiscardAlert}
        onConfirm={confirmDiscard}
      />

      <AttachmentReminderDialog
        open={attachmentReminderOpen}
        onOpenChange={(open) => {
          if (!open) cancelAttachmentReminder();
        }}
        onConfirm={confirmAttachmentReminder}
      />

      {/* PGP: over compose, as dialogs of their own (Escape closes only them). */}
      {passphraseOpen && pgpMode !== "off" && (
        <PgpPassphraseDialog
          mode={pgpMode}
          sending={pgpSending}
          onSend={handlePgpSend}
          onCancel={() => setPassphraseOpen(false)}
        />
      )}
      {missingKeysPending !== null && (
        <MissingKeysDialog
          recipients={missingKeysPending.recipients}
          onConfirm={handleMissingKeysConfirm}
          onCancel={() => setMissingKeysPending(null)}
        />
      )}

      {/* Attachment preview dialog */}
      {previewAttachment && draftId && (
        <AttachmentPreviewDialog
          attachment={{
            id: previewAttachment.id,
            filename: previewAttachment.filename,
            contentType: previewAttachment.contentType,
            size: previewAttachment.size,
          }}
          previewUrl={`${process.env.NEXT_PUBLIC_BASE_PATH || ""}/api/drafts/${draftId}/attachments/${previewAttachment.id}/content`}
          onClose={() => setPreviewAttId(null)}
        />
      )}

    </>
  );
}
