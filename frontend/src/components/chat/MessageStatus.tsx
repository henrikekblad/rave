import { CircleAlert, Clock } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import type { ChatMessage } from "@/types/chat";

type Status = NonNullable<ChatMessage["delivery_status"]>;

export function MessageStatus({ status }: { status: Status | "failed" | "sending" }) {
  const t = useTranslations("chat");
  const { state, read, delivered, total } = typeof status === "string"
    ? { state: status, read: 0, delivered: 0, total: null }
    : status;
  const isRead = state === "read";
  const count = isRead ? read : delivered;
  const complete = total !== null && count === total;
  function label() {
    if (state === "failed") return t("notSent");
    if (state === "sending") return t("sending");
    if (state === "sent") return t("statusSent");
    if (total === 1) return isRead ? t("statusRead") : t("statusDelivered");
    if (complete) return isRead ? t("readAllRecipients") : t("deliveredAllRecipients");
    if (total === null) return isRead ? t("readSome") : t("deliveredSome");
    return isRead ? t("readCount", { count, total }) : t("deliveredCount", { count, total });
  }
  const text = label();
  function check(x: number, filled: boolean, dim = false) {
    return (
      <g transform={`translate(${x} 0)`} opacity={dim ? 0.5 : 1}>
        <circle cx="7" cy="7" r="6" fill={filled ? "currentColor" : "none"} />
        <path d="M4 7l2 2 4-4" fill="none" stroke={filled ? "var(--background)" : "currentColor"} />
      </g>
    );
  }
  return (
    <span role="img" aria-label={text} title={text} className="ms-1 inline-flex align-middle">
      {state === "failed" ? <CircleAlert aria-hidden className="size-3.5 text-destructive" />
        : state === "sending" ? <Clock aria-hidden className="size-3.5" />
        : (
          <svg aria-hidden height="14" width={state === "sent" ? 14 : 26} stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round">
            {check(0, isRead)}
            {state !== "sent" && check(12, isRead && complete, !complete && !isRead)}
          </svg>
        )}
    </span>
  );
}
