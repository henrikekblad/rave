"use client";

import { useState, useCallback, useEffect, useMemo } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence } from "framer-motion";
import { X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useUiStore } from "@/stores/useUiStore";
import { createFadeSlideVariants, createScaleFadeVariants } from "@/lib/motion/variants";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { useTranslations } from "@/lib/i18n";
import { useContactBooks } from "@/hooks/useContacts";
import type { ContactBook, ContactInput } from "@/types/contact";

/** One entry per line, trimmed, empty lines dropped. */
function lines(text: string): string[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
}

const fieldClass =
  "w-full min-w-0 rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-xs placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-ring/50 focus-visible:ring-[3px] outline-none resize-none dark:bg-input/30";

/** Props for the ContactDialog component. */
type ContactDialogProps = {
  open: boolean;
  onClose: () => void;
  onSubmit: (data: ContactInput) => void;
  isPending: boolean;
  mode?: "create" | "edit";
  initialEmail?: string;
  initialName?: string;
  initialCompany?: string;
  initialNotes?: string;
  initialPhones?: string[];
  /** Addresses after the first. */
  initialEmails?: string[];
};

const NONE: string[] = [];
const NO_BOOKS: ContactBook[] = [];

export function ContactDialog({
  open,
  onClose,
  onSubmit,
  isPending,
  mode = "create",
  initialEmail = "",
  initialName = "",
  initialCompany = "",
  initialNotes = "",
  initialPhones = NONE,
  initialEmails = NONE,
}: ContactDialogProps) {
  const t = useTranslations("contacts");
  const tc = useTranslations("common");
  const [name, setName] = useState(initialName);
  const [email, setEmail] = useState(initialEmail);
  const [company, setCompany] = useState(initialCompany);
  const [notes, setNotes] = useState(initialNotes);
  const [phones, setPhones] = useState(initialPhones.join("\n"));
  const [moreEmails, setMoreEmails] = useState(initialEmails.join("\n"));
  // New contacts: kept in an address book of an account (the first one
  // offered), or in Rave only ("").
  const allBooks = useContactBooks(open && mode === "create").data;
  const books = useMemo(() => (allBooks ?? NO_BOOKS).filter((b) => b.can_write), [allBooks]);
  const [book, setBook] = useState<string | null>(null);
  const chosenBook = book ?? (books[0] ? String(books[0].id) : "");
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const overlayMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const contentMotionProps = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);

  // Reset form when dialog opens, seeding with any pre-filled values
  useEffect(() => {
    if (open) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- intentional reset on dialog open
      setName(initialName);
      setEmail(initialEmail);
      setCompany(initialCompany);
      setNotes(initialNotes);
      setPhones(initialPhones.join("\n"));
      setMoreEmails(initialEmails.join("\n"));
      setBook(null);
    }
  }, [open, initialEmail, initialName, initialCompany, initialNotes, initialPhones, initialEmails]);

  // Close on Escape
  useEffect(() => {
    if (!open) return;
    function handleKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") onClose();
    }
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [open, onClose]);

  const handleSubmit = useCallback(
    (e: React.FormEvent) => {
      e.preventDefault();
      if (!email.trim()) return;
      onSubmit({
        name: name.trim(),
        email: email.trim(),
        company: company.trim() || undefined,
        notes: notes.trim() || undefined,
        phones: lines(phones),
        emails: lines(moreEmails),
        ...(mode === "create" && chosenBook ? { book_id: Number(chosenBook) } : {}),
      });
    },
    [name, email, company, notes, phones, moreEmails, mode, chosenBook, onSubmit],
  );

  if (typeof document === "undefined") return null;

  return createPortal(
    <AnimatePresence>
      {open ? (
        <div className="fixed inset-0 z-50 flex items-center justify-center">
          {/* Overlay */}
          <AnimatedDiv
            data-testid="contact-dialog-overlay-transition"
            variants={overlayMotionProps}
            initial={overlayMotionProps.initial}
            animate={overlayMotionProps.animate}
            exit={overlayMotionProps.exit}
            className="absolute inset-0 bg-black/50"
            onClick={onClose}
          />

          {/* Dialog */}
          <AnimatedDiv
            data-testid="contact-dialog-content-transition"
            variants={contentMotionProps}
            initial={contentMotionProps.initial}
            animate={contentMotionProps.animate}
            exit={contentMotionProps.exit}
            className="relative z-10 w-full max-w-md rounded-lg border border-border bg-background p-6 shadow-xl"
          >
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-semibold text-foreground">
            {mode === "edit" ? t("editContact") : t("newContact")}
          </h2>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={onClose}
            className="text-muted-foreground"
            aria-label={tc("close")}
          >
            <X className="size-4" />
          </Button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4">
          <div className="space-y-1.5">
            <Label htmlFor="contact-name">{tc("name")}</Label>
            <Input
              id="contact-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("dialog.namePlaceholder")}
            />
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="contact-email">
              {t("dialog.email")} <span className="text-destructive" aria-hidden="true">*</span>
            </Label>
            <Input
              id="contact-email"
              type="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder={t("dialog.emailPlaceholder")}
              required
            />
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="contact-more-emails">{t("dialog.moreEmails")}</Label>
            <textarea
              id="contact-more-emails"
              value={moreEmails}
              onChange={(e) => setMoreEmails(e.target.value)}
              placeholder={t("dialog.onePerLine")}
              rows={2}
              className={fieldClass}
            />
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="contact-phones">{t("dialog.phones")}</Label>
            <textarea
              id="contact-phones"
              value={phones}
              onChange={(e) => setPhones(e.target.value)}
              placeholder={t("dialog.onePerLine")}
              rows={2}
              className={fieldClass}
            />
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="contact-company">{t("dialog.company")}</Label>
            <Input
              id="contact-company"
              value={company}
              onChange={(e) => setCompany(e.target.value)}
              placeholder={t("dialog.companyPlaceholder")}
            />
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="contact-notes">{t("dialog.notes")}</Label>
            <textarea
              id="contact-notes"
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              placeholder={t("dialog.notesPlaceholder")}
              rows={3}
              className={fieldClass}
            />
          </div>

          {mode === "create" && books.length > 0 && (
            <div className="space-y-1.5">
              <Label htmlFor="contact-book">{t("dialog.saveIn")}</Label>
              <select
                id="contact-book"
                value={chosenBook}
                onChange={(e) => setBook(e.target.value)}
                className="h-9 w-full rounded-md border border-input bg-background px-3 text-sm text-foreground outline-none focus:border-ring focus:ring-[3px] focus:ring-ring/50 dark:bg-input/30"
              >
                {books.map((b) => (
                  <option key={b.id} value={String(b.id)}>
                    {`${b.name} (${b.account})`}
                  </option>
                ))}
                <option value="">{t("dialog.raveOnly")}</option>
              </select>
            </div>
          )}

          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={onClose}
              disabled={isPending}
            >
              {tc("cancel")}
            </Button>
            <Button type="submit" disabled={isPending || !email.trim()}>
              {isPending
                ? mode === "edit" ? tc("saving") : t("dialog.creating")
                : mode === "edit" ? t("dialog.saveChanges") : t("dialog.create")}
            </Button>
          </div>
        </form>
          </AnimatedDiv>
        </div>
      ) : null}
    </AnimatePresence>,
    document.body,
  );
}
