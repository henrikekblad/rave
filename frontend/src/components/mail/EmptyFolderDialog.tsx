"use client";

import { useMemo, useRef } from "react";
import { useIsMutating } from "@tanstack/react-query";
import { AlertDialog } from "radix-ui";
import { AnimatePresence } from "framer-motion";
import { toast } from "sonner";
import { Loader2, Trash2 } from "lucide-react";
import { createFadeSlideVariants, createScaleFadeVariants } from "@/lib/motion/variants";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { useUiStore } from "@/stores/useUiStore";
import { useTranslations } from "@/lib/i18n";
import { emptyFolderKey, useEmptyFolder } from "@/hooks/useFolders";
import { cn } from "@/lib/utils";
import { DemoLocked, LOCKED_CLASS, useDemo } from "@/components/shared/DemoLocked";

interface EmptyFolderDialogProps {
  /** The trash or spam folder's full name. */
  folder: string;
  /** Its name as shown ("Trash", "Papperskorg"). */
  label: string;
  /** How many messages the folder has (from the folder list, not a filtered list). */
  total: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * Asks before deleting everything in the trash or spam folder for good, naming
 * the folder and how many messages it has, then does it and says how many
 * went. It stays open, its buttons off, until the server is done.
 */
export function EmptyFolderDialog({ folder, label, total, open, onOpenChange }: EmptyFolderDialogProps) {
  const t = useTranslations("folderTree");
  const tc = useTranslations("common");
  const emptyFolder = useEmptyFolder(folder);
  const pending = emptyFolder.isPending;
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const overlayMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const contentMotionProps = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);

  // Set at the click, before the mutation's pending state renders: a quick
  // second click sends nothing.
  const sending = useRef(false);
  const confirm = () => {
    if (sending.current || pending) return;
    sending.current = true;
    emptyFolder.mutate(undefined, {
      onSuccess: (data) => toast.success(t("emptied", { count: data.deleted })),
      onError: () => toast.error(t("emptyFailed")),
      onSettled: () => {
        sending.current = false;
        onOpenChange(false);
      },
    });
  };

  return (
    <AlertDialog.Root open={open} onOpenChange={(next) => !pending && onOpenChange(next)}>
      <AlertDialog.Portal>
        <AnimatePresence>
          {open ? (
            <>
              <AlertDialog.Overlay asChild>
                <AnimatedDiv
                  variants={overlayMotionProps}
                  initial="initial"
                  animate="animate"
                  exit="exit"
                  className="fixed inset-0 z-50 bg-black/40"
                />
              </AlertDialog.Overlay>
              <AlertDialog.Content asChild>
                <AnimatedDiv
                  variants={contentMotionProps}
                  initial="initial"
                  animate="animate"
                  exit="exit"
                  className="fixed left-1/2 top-1/2 z-50 w-[calc(100%-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 rounded-xl border border-border bg-background p-6 shadow-2xl"
                >
                  <AlertDialog.Title className="text-base font-semibold">
                    {t("emptyTitle", { count: total, folder: label })}
                  </AlertDialog.Title>
                  <AlertDialog.Description className="mt-2 text-sm text-muted-foreground">
                    {t("emptyDescription")}
                  </AlertDialog.Description>
                  <div className="mt-6 flex justify-end gap-3">
                    <AlertDialog.Cancel asChild>
                      <button
                        disabled={pending}
                        className="rounded-lg px-4 py-2 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
                      >
                        {tc("cancel")}
                      </button>
                    </AlertDialog.Cancel>
                    {/* Not an AlertDialog.Action: that would close the dialog at once. */}
                    <button
                      type="button"
                      onClick={confirm}
                      disabled={pending}
                      aria-busy={pending}
                      className="inline-flex items-center gap-2 rounded-lg bg-destructive px-4 py-2 text-sm font-medium text-destructive-foreground hover:bg-destructive/90 disabled:opacity-70"
                    >
                      {pending && <Loader2 className="size-4 animate-spin" aria-hidden />}
                      {pending ? t("emptying") : t("emptyConfirm")}
                    </button>
                  </div>
                </AnimatedDiv>
              </AlertDialog.Content>
            </>
          ) : null}
        </AnimatePresence>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

/**
 * "Empty trash" / "Empty spam", at the end of the quick filter row of that
 * folder: a spinner while the folder is being emptied, locked in the demo
 * (which refuses it).
 */
export function EmptyFolderButton({
  folder,
  kind,
  onOpen,
}: {
  folder: string;
  kind: "trash" | "spam";
  onOpen: () => void;
}) {
  const t = useTranslations("folderTree");
  const demo = useDemo();
  const pending = useIsMutating({ mutationKey: emptyFolderKey(folder) }) > 0;
  const className =
    "inline-flex shrink-0 items-center gap-1 rounded-full border border-destructive/40 px-2.5 py-0.5 text-xs font-medium text-destructive transition-colors";
  const label = kind === "trash" ? t("emptyTrash") : t("emptySpam");
  if (demo) {
    return (
      <DemoLocked reason="lockedJobs" note="popover">
        {(locked) => (
          <button type="button" className={cn(className, LOCKED_CLASS)} {...locked}>
            <Trash2 className="size-3" aria-hidden />
            {label}
          </button>
        )}
      </DemoLocked>
    );
  }
  return (
    <button
      type="button"
      onClick={onOpen}
      disabled={pending}
      aria-busy={pending}
      data-folder={folder}
      className={cn(className, "hover:bg-destructive/10 disabled:opacity-50")}
    >
      {pending ? <Loader2 className="size-3 animate-spin" aria-hidden /> : <Trash2 className="size-3" aria-hidden />}
      {pending ? t("emptying") : label}
    </button>
  );
}
