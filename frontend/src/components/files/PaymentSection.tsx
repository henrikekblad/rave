"use client";

import { useState } from "react";
import { toast } from "sonner";
import { Check, ChevronRight, Copy, Save } from "lucide-react";
import { Button } from "@/components/ui/button";
import { usePaymentDetails, useReadPaymentDetails } from "@/hooks/useDocFields";
import { copyText } from "@/lib/clipboard";
import { ApiRequestError, errorMessage } from "@/lib/apiErrors";
import { formatDate, formatNumber } from "@/lib/i18n/format";
import { useLocale, useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { PaymentItem } from "@/types/docFields";

const OPEN_KEY = "rave.files.paymentOpen";

/** The label of an account's kind and of a reference's (`PaymentItem.kind`). */
const ACCOUNT_KINDS: Partial<Record<string, "bankgiro" | "plusgiro" | "iban" | "noAccount" | "dkAccount" | "fik" | "dkGiro">> = {
  bankgiro: "bankgiro",
  plusgiro: "plusgiro",
  iban: "iban",
  no_account: "noAccount",
  dk_account: "dkAccount",
  fik: "fik",
  dk_giro: "dkGiro",
};
const REFERENCE_KINDS: Partial<Record<string, "ocr" | "rf" | "kid" | "fiReference" | "qrReference" | "fikId">> = {
  ocr: "ocr",
  rf: "rf",
  kid: "kid",
  fi_reference: "fiReference",
  qr_reference: "qrReference",
  fik: "fikId",
};

/** The receipt's or direct debit's marker by the title. */
const MARKER = "mr-auto rounded bg-muted px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wide text-muted-foreground";

function initiallyOpen(): boolean {
  try {
    return localStorage.getItem(OPEN_KEY) !== "0";
  } catch {
    return true;
  }
}

/** `2026-12-28` as a local date (not UTC midnight). */
function localDate(iso: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])) : null;
}

/** What is shown and what is copied for a value. */
function shown(item: PaymentItem): { text: string; copy: string } {
  switch (item.role) {
    case "due": {
      const d = localDate(item.value);
      const text = d ? formatDate(d) : item.value;
      return { text, copy: text };
    }
    case "amount":
    case "paid":
    case "vat": {
      const n = Number(item.value);
      if (!Number.isFinite(n)) return { text: item.value, copy: item.copy };
      const two = { minimumFractionDigits: 2, maximumFractionDigits: 2 };
      const amount = formatNumber(n, two);
      return { text: item.currency ? `${amount} ${item.currency}` : amount, copy: formatNumber(n, { ...two, useGrouping: false }) };
    }
    case "account":
      // The BIC has a line of its own.
      return { text: item.value.replace(/\s*\(BIC [^)]*\)$/, ""), copy: item.copy };
    default:
      return { text: item.value, copy: item.copy };
  }
}

/**
 * The *Payment* section of a file's details: the due date, amount,
 * account, reference and payee found in it (its QR codes, the payment
 * slip's line, its text; `GET /api/files/{id}/document/payment`), each with
 * a copy button for paying in a bank's app and where it was found. Not
 * there when nothing is found. Strong finds are written to the payment
 * fields by themselves; *Save to fields* writes the rest (values set by
 * hand stay). Open at first; closing it is remembered.
 *
 * `path`: where to read them instead (a share's recipient,
 * `guestPaymentPath`); `readOnly`: no *Save to fields* and nothing about
 * the file's own fields, only what was found.
 * A receipt (`kind` `receipt`) shows only the amount paid and the VAT,
 * marked *Paid*, never saved to the fields; an invoice paid by direct
 * debit (`direct_debit`) its due date and amount, marked *Autogiro*.
 */
export function PaymentSection({ fileId, path, readOnly = false }: { fileId: number; path?: string; readOnly?: boolean }) {
  const t = useTranslations("files.payment");
  const locale = useLocale();
  const [open, setOpen] = useState(initiallyOpen);
  const { data } = usePaymentDetails(fileId, path);
  const save = useReadPaymentDetails();
  if (!data || data.items.length === 0) return null;
  const bodyId = `file-payment-${fileId}`;
  const unsaved = !readOnly && data.items.some((i) => !i.saved && i.other === null);

  const toggle = () => {
    const next = !open;
    setOpen(next);
    try {
      localStorage.setItem(OPEN_KEY, next ? "1" : "0");
    } catch {
      // Private mode: only for now.
    }
  };

  const copy = async (what: string, text: string) => {
    if (await copyText(text)) toast.success(t("copied", { what }));
    else toast.error(t("copyFailed"));
  };

  const saveAll = () =>
    save.mutate(
      { id: fileId, lang: locale },
      {
        onSuccess: () => toast.success(t("savedToFields")),
        onError: (e) => toast.error(e instanceof ApiRequestError && e.code === "DOC_NO_PAYMENT" ? t("noneFound") : errorMessage(e)),
      },
    );

  const label = (item: PaymentItem) => {
    switch (item.role) {
      case "due":
        return t("due");
      case "amount":
        return t("amount");
      case "paid":
        return t("paidAmount");
      case "vat":
        return t("vat");
      case "account":
        return t(ACCOUNT_KINDS[item.kind ?? ""] ?? "account");
      case "reference":
        return t(REFERENCE_KINDS[item.kind ?? ""] ?? "reference");
      default:
        return t("payee");
    }
  };

  const source = (s: string) => (s === "qr" ? t("sourceQr") : s === "slip" ? t("sourceSlip") : t("sourceText"));

  const row = (key: string, name: string, text: string, copyValue: string, item: PaymentItem) => (
    <div key={key} className="contents" data-testid={`file-payment-${key}`}>
      <dt className="text-muted-foreground">{name}</dt>
      <dd className="flex min-w-0 items-center gap-1.5">
        <span className="min-w-0 break-words font-medium tabular-nums" data-testid={`file-payment-${key}-value`}>
          {text}
        </span>
        {item.saved && !readOnly && <Check className="size-3 shrink-0 text-muted-foreground" aria-label={t("inField")} />}
        <span className="ml-auto flex shrink-0 items-center gap-1">
          <span className="text-[10px] uppercase tracking-wide text-muted-foreground/70" title={t("foundIn", { source: source(item.source) })}>
            {source(item.source)}
          </span>
          <Button
            variant="ghost"
            size="icon-xs"
            aria-label={t("copy", { what: name })}
            title={t("copy", { what: name })}
            onClick={() => void copy(name, copyValue)}
            data-testid={`file-payment-${key}-copy`}
          >
            <Copy className="size-3.5" />
          </Button>
        </span>
      </dd>
      {item.other !== null && !readOnly && (
        <dd className="col-start-2 -mt-1 text-xs text-muted-foreground" data-testid={`file-payment-${key}-other`}>
          {t("fieldHas", { value: item.other })}
        </dd>
      )}
    </div>
  );

  return (
    <section data-testid="file-payment">
      <div className="mb-1 flex items-center justify-between gap-2">
        <button
          type="button"
          className="-ml-1 inline-flex items-center gap-1 rounded px-1 text-xs font-medium uppercase tracking-wide text-muted-foreground hover:text-foreground"
          aria-expanded={open}
          aria-controls={bodyId}
          onClick={toggle}
          data-testid="file-payment-toggle"
        >
          <ChevronRight className={cn("size-3.5 transition-transform", open && "rotate-90")} aria-hidden />
          {t("title")}
        </button>
        {data.kind === "receipt" && (
          <span className={MARKER} title={t("paidHint")} data-testid="file-payment-marker-paid">
            {t("paidMarker")}
          </span>
        )}
        {data.kind === "direct_debit" && (
          <span className={MARKER} title={t("directDebitHint")} data-testid="file-payment-marker-direct-debit">
            {t("directDebitMarker")}
          </span>
        )}
        {open && unsaved && data.kind !== "receipt" && (
          <Button variant="outline" size="xs" title={t("saveHint")} disabled={save.isPending} onClick={saveAll} data-testid="file-payment-save">
            <Save className="size-3.5" />
            {t("save")}
          </Button>
        )}
      </div>
      {open && (
        <dl id={bodyId} className="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 gap-y-1.5 text-sm">
          {data.items.map((item) => {
            const s = shown(item);
            const main = row(item.role, label(item), s.text, s.copy, item);
            if (item.role !== "account" || !item.bic) return main;
            return [main, row("bic", t("bic"), item.bic, item.bic, { ...item, other: null })];
          })}
        </dl>
      )}
    </section>
  );
}
