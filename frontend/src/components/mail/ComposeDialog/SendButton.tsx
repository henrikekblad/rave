"use client";

import { useMemo } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Loader2, Send } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { useUiStore } from "@/stores/useUiStore";
import { createFadeSlideVariants } from "@/lib/motion/variants";
import { SendLaterMenu } from "./SendLaterMenu";

/** Send, with "Sending…" while it is queued, and Send later beside it. */
export function SendButton({
  disabled,
  sending,
  onSend,
}: {
  disabled: boolean;
  sending: boolean;
  onSend: (at?: Date) => void;
}) {
  const t = useTranslations("compose");
  const tc = useTranslations("common");
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const shouldAnimate = effectiveAnimationMode !== "off";
  const sendFeedbackMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const serializedSendFeedbackMotionProps = useMemo(() => JSON.stringify(sendFeedbackMotionProps), [sendFeedbackMotionProps]);
  return (
    <div className="inline-flex items-stretch">
      <button
        onClick={() => onSend()}
        disabled={disabled}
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
        disabled={disabled}
        onPick={(at) => onSend(at)}
      />
    </div>
  );
}
