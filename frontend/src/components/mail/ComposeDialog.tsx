"use client";

import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "radix-ui";
import { AnimatePresence, motion } from "framer-motion";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import {
  Send,
  X,
  AlertTriangle,
  Paperclip,
  FolderOpen,
  Loader2,
  Save,
  Maximize2,
  PanelRight,
  PictureInPicture2,
  Minimize2,
  FileText,
  Code,
  PenLine,
  Lock,
  LockOpen,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import {
  useComposeStore,
} from "@/stores/useComposeStore";
import { useServerCapability } from "@/hooks/usePgp";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import { isTextEntry } from "@/hooks/useSoftKeyboardOpen";
import { createFadeSlideVariants, createScaleFadeVariants } from "@/lib/motion/variants";
import { getMotionTokens } from "@/lib/motion/config";
import {
  countRecipients,
  plainToHtml,
  picturesFrom,
  DiscardAlertDialog,
  AttachmentPreviewDialog,
  AttachmentReminderDialog,
  PgpPassphraseDialog,
  MissingKeysDialog,
  SendLaterMenu,
  FollowUpMenu,
} from "./ComposeDialog/index";
import { RecipientInput } from "./ComposeDialog/RecipientInput";
import { useComposeKeys } from "./ComposeDialog/useComposeKeys";
import { useComposeWindow } from "./ComposeDialog/useComposeWindow";
import { useComposeSignature } from "./ComposeDialog/useComposeSignature";
import { useComposeAttachments } from "./ComposeDialog/useComposeAttachments";
import { useComposeDraft } from "./ComposeDialog/useComposeDraft";
import { useComposeSend } from "./ComposeDialog/useComposeSend";
import { useComposePgp, usePgpAvailable } from "./ComposeDialog/useComposePgp";
import { AttachmentChips, DropOverlay } from "./ComposeDialog/ComposeAttachments";
import { ComposeReplyPresence } from "./SharedConversation";
import { DemoLocked, LOCKED_CLASS } from "@/components/shared/DemoLocked";
import dynamic from "next/dynamic";
import { sanitizeHtml } from "@/lib/sanitize";
import { stripRemoteResources } from "@/lib/remoteResources";
import { useTranslations } from "@/lib/i18n";
import { AttachFromFilesDialog } from "@/components/files/AttachFromFilesDialog";

const RichTextEditor = dynamic(
  () => import("@/components/mail/RichTextEditor").then((mod) => mod.RichTextEditor),
  { ssr: false }
);

export function ComposeDialog() {
  const {
    isOpen,
    mode,
    to,
    cc,
    bcc,
    subject,
    body,
    quotedHtml,
    quotedText,
    inReplyTo,
    draftId,
    showCc,
    showBcc,
    attachments,
    fromIdentityId,
    isHtml,
    signatureEnabled,
    setField,
    setShowCc,
    setShowBcc,
    setIsHtml,
    pgpMode,
    setPgpMode,
    pgpInline,
    setPgpInline,
    followUpDays,
    setFollowUpDays,
  } = useComposeStore();
  const t = useTranslations("compose");
  const tc = useTranslations("common");

  // The public demo refuses uploads: attach and inline images are shown
  // disabled with why (a drop still reaches the server, which says no).
  const demo = useServerCapability("demo", false);
  const { pgpKeys, hasPgpKeys } = usePgpAvailable();
  const {
    uploadPending,
    attachmentsBusy,
    pruneRemovedInlineImages,
    fileInputRef,
    handleAttachFiles,
    handleFileSelected,
    filesOn,
    linksOn,
    imageSources,
    pickingFromFiles,
    setPickingFromFiles,
    fetchingFromFiles,
    attachFromFiles,
    attachFromImmich,
    insertLinks,
    handleImageUpload,
    handleRemoveAttachment,
    previewAttachment,
    setPreviewAttId,
    isDragging,
    dropHandlers,
  } = useComposeAttachments();
  const [quoteExpanded, setQuoteExpanded] = useState(false);
  const {
    isMobile,
    expanded,
    setExpanded,
    attachWindow,
    floating,
    paneRect,
    pane,
    canDock,
    windowed,
    toWindow,
    toFull,
    toPane,
  } = useComposeWindow(isOpen);
  const toInputRef = useRef<HTMLInputElement>(null);
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const shouldAnimate = effectiveAnimationMode !== "off";
  const motionTokens = useMemo(() => getMotionTokens(effectiveAnimationMode), [effectiveAnimationMode]);
  // The quoted original is mail HTML shown in the app's own document: sanitize it.
  // One object per quote: React 19 writes the HTML again for a new object, dropping a selection in it.
  const quoteInner = useMemo(
    () => ({ __html: quotedHtml ? sanitizeHtml(stripRemoteResources(quotedHtml).cleaned) : "" }),
    [quotedHtml],
  );
  const overlayMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const contentMotionProps = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);
  const sendFeedbackMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const serializedSendFeedbackMotionProps = useMemo(() => JSON.stringify(sendFeedbackMotionProps), [sendFeedbackMotionProps]);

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
            <div
              className="flex items-center justify-between border-b border-border px-4 py-3"
              onClick={isMobile && !expanded ? () => setExpanded(true) : undefined}
              onPointerDown={windowed ? floating.dragProps.onPointerDown : undefined}
              onDoubleClick={
                isMobile
                  ? undefined
                  : (e) => {
                      if ((e.target as HTMLElement).closest("button, input, a")) return;
                      if (expanded) toWindow();
                      else toFull();
                    }
              }
              style={isMobile && !expanded ? { cursor: "pointer" } : windowed ? floating.dragProps.style : undefined}
            >
              <div className="flex items-center gap-2">
                <Dialog.Title className="text-sm font-semibold">
                  {t("title", { mode })}
                </Dialog.Title>
                {saveError ? (
                  <span className="text-xs text-destructive" title={saveError} data-testid="compose-not-saved">
                    {t("notSaved")}
                  </span>
                ) : (
                  unsaved && (
                    <span className="size-1.5 rounded-full bg-muted-foreground/50" title={t("unsavedChanges")} />
                  )
                )}
              </div>
              <div className="flex items-center gap-1">
                {canDock && (
                  <button
                    type="button"
                    data-testid={pane ? "compose-pop-out" : "compose-dock"}
                    onClick={(e) => { e.stopPropagation(); if (pane) toWindow(); else toPane(); }}
                    className="hidden md:flex rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                    title={pane ? t("popOut") : t("dockInPane")}
                    aria-label={pane ? t("popOut") : t("dockInPane")}
                  >
                    {pane ? <PictureInPicture2 className="size-4" /> : <PanelRight className="size-4" />}
                  </button>
                )}
                <button
                  type="button"
                  data-testid="compose-maximize"
                  onClick={(e) => { e.stopPropagation(); if (expanded) toWindow(); else toFull(); }}
                  className="hidden md:flex rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                  title={expanded ? t("minimize") : t("maximize")}
                >
                  {expanded ? (
                    <Minimize2 className="size-4" />
                  ) : (
                    <Maximize2 className="size-4" />
                  )}
                </button>
                {isMobile && expanded && (
                  <button
                    onClick={() => setExpanded(false)}
                    className="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                    title={t("collapse")}
                  >
                    <Minimize2 className="size-4" />
                  </button>
                )}
                {isMobile && (
                  // On phones the footer scrolls sideways and its Discard is off screen.
                  <button
                    type="button"
                    onClick={handleDiscard}
                    className="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                    title={tc("discard")}
                    aria-label={tc("discard")}
                    data-testid="compose-discard-header"
                  >
                    <Trash2 className="size-4" />
                  </button>
                )}
                <Dialog.Close asChild>
                  <button
                    className="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                    title={tc("close")}
                  >
                    <X className="size-4" />
                  </button>
                </Dialog.Close>
              </div>
            </div>

            {/* Fields */}
            <div className="flex flex-col border-b border-border">
              {identities && identities.length > 1 && (
                <div className="flex items-center border-b border-border/50 px-4">
                  <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
                    {t("from")}
                  </label>
                  <select
                    value={fromIdentityId ?? ""}
                    onChange={(e) => changeIdentity(e.target.value ? Number(e.target.value) : null)}
                    className="flex-1 bg-transparent py-2 text-sm outline-none"
                  >
                    {identities.map((identity) => (
                      <option key={identity.id} value={identity.id}>
                        {identity.display_name
                          ? `${identity.display_name} <${identity.email}>`
                          : identity.email}
                      </option>
                    ))}
                  </select>
                </div>
              )}
              <div className="flex items-center border-b border-border/50 px-4">
                <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
                  {t("to")}
                </label>
                <RecipientInput
                  inputRef={toInputRef}
                  value={to}
                  onChange={(v) => setField("to", v)}
                  placeholder={t("recipients")}
                />
                <div className="ml-2 flex items-center gap-1">
                  {!showCc && (
                    <button
                      className="text-xs text-muted-foreground hover:text-foreground"
                      onClick={() => setShowCc(true)}
                    >
                      {t("cc")}
                    </button>
                  )}
                  {!showBcc && (
                    <button
                      className="text-xs text-muted-foreground hover:text-foreground"
                      onClick={() => setShowBcc(true)}
                    >
                      {t("bcc")}
                    </button>
                  )}
                </div>
              </div>

              {showCc && (
                <div className="flex items-center border-b border-border/50 px-4">
                  <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
                    {t("cc")}
                  </label>
                  <RecipientInput
                    value={cc}
                    onChange={(v) => setField("cc", v)}
                  />
                </div>
              )}

              {showBcc && (
                <div className="flex items-center border-b border-border/50 px-4">
                  <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
                    {t("bcc")}
                  </label>
                  <RecipientInput
                    value={bcc}
                    onChange={(v) => setField("bcc", v)}
                  />
                </div>
              )}

              <div className="flex items-center px-4">
                <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
                  {t("subject")}
                </label>
                <input
                  type="text"
                  value={subject}
                  onChange={(e) => setField("subject", e.target.value)}
                  className="flex-1 bg-transparent py-2 text-sm outline-none placeholder:text-muted-foreground/50"
                />
              </div>
            </div>

            {/* Recipient count warning */}
            {countRecipients(to, cc, bcc) > 10 && (
              <div className="flex items-center gap-2 border-b border-yellow-300/50 bg-yellow-50 px-4 py-2 dark:border-yellow-700/50 dark:bg-yellow-950/30">
                <AlertTriangle className="size-4 shrink-0 text-yellow-600 dark:text-yellow-500" />
                <span className="text-xs text-yellow-700 dark:text-yellow-400">
                  {t("tooManyRecipients", { count: 10 })}
                </span>
              </div>
            )}

            {/* Attachments */}
            <AttachmentChips attachments={attachments} onPreview={setPreviewAttId} onRemove={handleRemoveAttachment} />

            {/* Body */}
            <div data-compose-body className="flex flex-1 flex-col min-h-0">
              {isHtml ? (
                <RichTextEditor
                  content={body}
                  onChange={(html) => setField("body", html)}
                  onImageUpload={demo ? undefined : handleImageUpload}
                  imageUploadLocked={demo}
                  imageSources={imageSources}
                  placeholder={t("bodyPlaceholder")}
                  className="flex-1 overflow-auto"
                  templates={{ to, subject, onSubject: (s) => setField("subject", s) }}
                />
              ) : (
                <textarea
                  value={body}
                  onChange={(e) => setField("body", e.target.value)}
                  onPaste={(e) => {
                    // A picture pasted into a plain-text mail: the mail becomes rich text with the
                    // picture where the cursor was (plain text cannot hold one).
                    const pictures = demo ? [] : picturesFrom(e.clipboardData);
                    if (pictures.length === 0) return;
                    e.preventDefault();
                    const at = e.currentTarget.selectionStart ?? body.length;
                    const before = body.slice(0, at);
                    const after = body.slice(e.currentTarget.selectionEnd ?? at);
                    void (async () => {
                      const urls = (await Promise.all(pictures.map((f) => handleImageUpload(f)))).filter((u): u is string => !!u);
                      if (urls.length === 0) return;
                      const imgs = urls.map((u) => `<p><img src="${u.replace(/"/g, "&quot;")}" alt=""></p>`).join("");
                      setField("body", plainToHtml(before) + imgs + (after ? plainToHtml(after) : ""));
                      setIsHtml(true);
                      toast.info(t("switchedToRichForPicture"));
                    })();
                  }}
                  placeholder={t("bodyPlaceholder")}
                  className="flex-1 resize-none overflow-auto bg-transparent px-4 py-3 text-sm outline-none placeholder:text-muted-foreground/50"
                />
              )}
            </div>

            {/* Collapsed quoted content for replies - sits inside the body area */}
            {(quotedHtml || quotedText) && (
              <div className="px-4 pb-2">
                <button
                  type="button"
                  onClick={() => setQuoteExpanded((v) => !v)}
                  className="rounded px-1.5 py-0.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  aria-expanded={quoteExpanded}
                  aria-label={quoteExpanded ? t("hideQuoted") : t("showQuoted")}
                >
                  <span className="tracking-widest">···</span>
                </button>
                <div
                  className={cn(
                    "overflow-hidden",
                    shouldAnimate && "transition-[max-height]",
                    quoteExpanded ? "max-h-48" : "max-h-0",
                  )}
                  style={shouldAnimate ? { transitionDuration: `${motionTokens.duration.normal * 1000}ms` } : undefined}
                >
                  <div className="mt-2 overflow-y-auto border-l-2 border-border pl-3 text-sm text-muted-foreground" style={{ maxHeight: "11rem" }}>
                    {isHtml && quotedHtml ? (
                      <div
                        className="mail-rich prose prose-sm max-w-none dark:prose-invert"
                        dangerouslySetInnerHTML={quoteInner}
                      />
                    ) : (
                      <pre className="whitespace-pre-wrap font-sans text-xs">{quotedText}</pre>
                    )}
                  </div>
                </div>
              </div>
            )}

            {hasPgpKeys && pgpMode !== "off" && pgpInline && (
              <p
                data-testid="compose-pgp-inline-notice"
                className="border-t border-border px-4 py-2 text-xs text-muted-foreground"
              >
                {t("pgpInlineNotice", { mode: pgpMode, html: isHtml ? "yes" : "no" })}
              </p>
            )}

            {/* Footer: on phones a row that scrolls sideways (no bar), so
                Discard and the buttons before it stay reachable on narrow
                screens instead of being cut off. */}
            <div
              data-testid="compose-footer"
              className="flex items-center justify-between gap-2 border-t border-border px-4 py-3 max-md:overflow-x-auto max-md:overscroll-x-contain max-md:[scrollbar-width:none] max-md:[&::-webkit-scrollbar]:hidden [&>*]:shrink-0"
            >
              <div className="flex items-center gap-2">
                <div className="inline-flex items-stretch">
                <button
                  onClick={() => handleSend()}
                  disabled={
                    sending ||
                    attachmentsBusy ||
                    (!to.trim() && !cc.trim() && !bcc.trim())
                  }
                  className={cn(
                    "inline-flex items-center gap-2 rounded-l-lg px-4 py-2 text-sm font-medium transition-colors",
                    "bg-primary text-primary-foreground hover:bg-primary/90",
                    "disabled:cursor-not-allowed disabled:opacity-50"
                  )}
                >
                  {shouldAnimate ? (
                    <AnimatePresence mode="wait" initial={false}>
                      <motion.span
                        key={sending ? "pending" : "idle"}
                        data-testid="compose-send-feedback-transition"
                        data-motion-props={serializedSendFeedbackMotionProps}
                        initial="initial"
                        animate="animate"
                        exit="exit"
                        variants={sendFeedbackMotionProps}
                        className="inline-flex items-center gap-2"
                      >
                        {sending ? (
                          <>
                            <Loader2 className="size-4 animate-spin" />
                            {t("sending")}
                          </>
                        ) : (
                          <>
                            <Send className="size-4" />
                            {tc("send")}
                          </>
                        )}
                      </motion.span>
                    </AnimatePresence>
                  ) : sending ? (
                    <>
                      <Loader2 className="size-4 animate-spin" />
                      {t("sending")}
                    </>
                  ) : (
                    <>
                      <Send className="size-4" />
                      {tc("send")}
                    </>
                  )}
                </button>
                <SendLaterMenu
                  disabled={
                    sending ||
                    attachmentsBusy ||
                    (!to.trim() && !cc.trim() && !bcc.trim())
                  }
                  onPick={(at) => handleSend(at)}
                />
                </div>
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
                  onClick={() => saveDraft(true)}
                  disabled={saveDraftMutation.isPending}
                  className="rounded-lg p-2 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
                  title={t("saveDraft")}
                >
                  {saveDraftMutation.isPending ? (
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
                  onClick={handleDiscard}
                  className="rounded-lg px-3 py-2 text-sm text-muted-foreground hover:bg-accent hover:text-foreground max-md:hidden"
                >
                  {tc("discard")}
                </button>
              </div>
            </div>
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
