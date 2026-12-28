/**
 * Risky attachments (#268): the server finds why a file may be dangerous
 * (backend/src/messages/attachment_risk.rs, the one list of rules) and sends
 * the reasons with each attachment. Here they are put in words, and a
 * warning (not a notice) asks before the file is opened, downloaded or
 * saved to Files. Nothing is blocked.
 */
import type { AttachmentMeta } from "@/types/generated/AttachmentMeta";
import type { AttachmentRisk } from "@/types/generated/AttachmentRisk";
import { confirmDialog } from "@/components/shared/confirmStore";
import type { useTranslations } from "@/lib/i18n";

type Translate = ReturnType<typeof useTranslations<"reader.attachmentRisk">>;

/** The reasons that ask before the file is opened. */
export function riskWarnings(att: Pick<AttachmentMeta, "risk">): AttachmentRisk[] {
  return (att.risk ?? []).filter((r) => r.level === "warning");
}

/** Whether opening, downloading or saving the file asks first. */
export function needsConfirm(att: Pick<AttachmentMeta, "risk">): boolean {
  return riskWarnings(att).length > 0;
}

/** Bidirectional controls that make a name read in another order (U+202E: `invoice<U+202E>fdp.exe`). */
const BIDI_CONTROLS = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g;

/** A file name as it really is, without the characters that reorder it. */
export function plainName(name: string): string {
  return name.replace(BIDI_CONTROLS, "");
}

/** One reason in words; `t` is `useTranslations("reader.attachmentRisk")`. */
export function riskText(t: Translate, risk: AttachmentRisk): string {
  const detail = risk.detail ?? "";
  const ext = `.${detail}`;
  switch (risk.kind) {
    case "program":
      return t("program", { ext });
    case "script":
      return t("script", { ext });
    case "disk_image":
      return t("diskImage", { ext });
    case "office_macros":
      return t("officeMacros", { ext });
    case "web_page":
      return t("webPage", { ext });
    case "double_extension": {
      const dot = detail.lastIndexOf(".");
      return t("doubleExtension", { decoy: `.${detail.slice(0, dot)}`, real: `.${detail.slice(dot + 1)}` });
    }
    case "hidden_characters":
      return t("hiddenCharacters", { name: detail });
    case "disguised_program":
      return t("disguisedProgram");
    case "type_mismatch":
      return t("typeMismatch", { type: detail });
    case "archive_contains":
      return t("archiveContains", { name: detail });
    case "archive_encrypted":
      return t("archiveEncrypted");
    case "archive_unchecked":
      return t("archiveUnchecked");
  }
}

/** All of an attachment's reasons in words, warnings first. */
export function riskTexts(t: Translate, att: Pick<AttachmentMeta, "risk">): string[] {
  const risks = [...(att.risk ?? [])].sort((a, b) => Number(a.level === "notice") - Number(b.level === "notice"));
  return risks.map((r) => riskText(t, r));
}

/**
 * Asks before a risky attachment is opened, downloaded or saved: its name
 * and the reasons. True when the user goes on (or nothing needs asking).
 */
export async function confirmRiskyAttachment(t: Translate, att: Pick<AttachmentMeta, "risk" | "filename">, fallbackName: string): Promise<boolean> {
  const warnings = riskWarnings(att);
  if (warnings.length === 0) return true;
  const name = plainName(att.filename ?? fallbackName);
  const reasons = warnings.map((r) => `• ${riskText(t, r)}`).join("\n");
  return confirmDialog({
    title: t("confirmTitle"),
    message: `${name}\n\n${reasons}\n\n${t("confirmAdvice")}`,
    confirmLabel: t("confirmGoOn"),
    destructive: true,
  });
}
