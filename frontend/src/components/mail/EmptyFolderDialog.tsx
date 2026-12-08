"use client";

import { useMemo } from "react";
import { AlertDialog } from "radix-ui";
import { AnimatePresence } from "framer-motion";
import { toast } from "sonner";
import { Trash2 } from "lucide-react";
import { createFadeSlideVariants, createScaleFadeVariants } from "@/lib/motion/variants";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { useUiStore } from "@/stores/useUiStore";
import { useTranslations } from "@/lib/i18n";
import { useEmptyFolder } from "@/hooks/useFolders";

interface EmptyFolderDialogProps {
  /** The trash or spam folder's full name. */
  folder: string;
  kind: "trash" | "spam";
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * Asks before deleting everything in the trash or spam folder for good, then
 * does it and says how many messages went.
 */
export function EmptyFolderDialog({ folder, kind, open, onOpenChange }: EmptyFolderDialogProps) {
  const t = useTranslations("folderTree");
  const tc = useTranslations("common");
  const emptyFolder = useEmptyFolder();
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const overlayMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const contentMotionProps = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);

  const confirm = () => {
    emptyFolder.mutate(
      { folder },
      {
        onSuccess: (data) => toast.success(t("emptied", { count: data.deleted })),
        onError: () => toast.error(t("emptyFailed")),
      },
    );
  };

  return (
    <AlertDialog.Root open={open} onOpenChange={onOpenChange}>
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
                    {kind === "trash" ? t("emptyTrashTitle") : t("emptySpamTitle")}
                  </AlertDialog.Title>
                  <AlertDialog.Description className="mt-2 text-sm text-muted-foreground">
                    {t("emptyDescription")}
                  </AlertDialog.Description>
                  <div className="mt-6 flex justify-end gap-3">
                    <AlertDialog.Cancel asChild>
                      <button className="rounded-lg px-4 py-2 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground">
                        {tc("cancel")}
                      </button>
                    </AlertDialog.Cancel>
                    <AlertDialog.Action asChild>
                      <button
                        onClick={confirm}
                        className="rounded-lg bg-destructive px-4 py-2 text-sm font-medium text-destructive-foreground hover:bg-destructive/90"
                      >
                        {t("emptyConfirm")}
                      </button>
                    </AlertDialog.Action>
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

/** "Empty trash" / "Empty spam" above the list of that folder. */
export function EmptyFolderBar({
  folder,
  kind,
  onOpen,
  pending,
}: {
  folder: string;
  kind: "trash" | "spam";
  onOpen: () => void;
  pending?: boolean;
}) {
  const t = useTranslations("folderTree");
  return (
    <div className="flex shrink-0 items-center justify-end border-b border-border px-4 py-1.5" data-folder={folder}>
      <button
        type="button"
        onClick={onOpen}
        disabled={pending}
        className="flex items-center gap-1.5 rounded-md px-2 py-1 text-xs font-medium text-destructive transition-colors hover:bg-destructive/10 disabled:opacity-50"
      >
        <Trash2 className="size-3.5" />
        {kind === "trash" ? t("emptyTrash") : t("emptySpam")}
      </button>
    </div>
  );
}
