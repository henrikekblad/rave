"use client";

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence } from "framer-motion";
import { useAutocomplete } from "@/hooks/useAutocomplete";
import type { RecipientSort } from "@/lib/fuzzySearch";
import { Chip } from "@/components/ui/Chip";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { createFadeSlideVariants } from "@/lib/motion/variants";
import { useIsMobile } from "@/hooks/useIsMobile";
import { BookUser } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import { cleanRecipient, recipientAddressValid } from "@/lib/recipients";

type RecipientInputProps = {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  inputRef?: React.Ref<HTMLInputElement>;
};

/** Highlighted suggestion text - renders fuzzy match <mark> tags from search results. */
function HighlightedText({ html }: { html: string }) {
  return (
    <span
      dangerouslySetInnerHTML={{ __html: html }}
      className="[&_mark]:bg-primary/20 [&_mark]:font-semibold [&_mark]:text-primary"
    />
  );
}

const RECIPIENT_SORT_KEY = "rav-recipient-sort";

/** The chosen order of suggestions (per device): recent contacts first, or A–Z. */
function readRecipientSort(): RecipientSort {
  try {
    return localStorage.getItem(RECIPIENT_SORT_KEY) === "az" ? "az" : "recent";
  } catch {
    return "recent";
  }
}

function parseRecipients(value: string): string[] {
  return value.split(",").map((s) => s.trim()).filter(Boolean);
}

function serializeRecipients(tokens: string[]): string {
  return tokens.join(", ");
}

export function RecipientInput({ value, onChange, placeholder, inputRef }: RecipientInputProps) {
  const t = useTranslations("compose.recipient");
  const [inputValue, setInputValue] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [dropdownOpen, setDropdownOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);
  const dropdownRef = useRef<HTMLDivElement>(null);
  // On desktop the list is drawn on the page (fixed, under the field) so it can
  // reach past the edge of the compose window; on phones compose is full screen.
  const floating = !useIsMobile();
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const dropdownVariants = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);

  const tokens = useMemo(() => parseRecipients(value), [value]);

  const query = inputValue.trim();
  const [sort, setSortState] = useState<RecipientSort>(readRecipientSort);
  const setSort = (next: RecipientSort) => {
    setSortState(next);
    setSelectedIndex(0);
    try {
      localStorage.setItem(RECIPIENT_SORT_KEY, next);
    } catch {
      // not remembered
    }
  };
  const { results } = useAutocomplete(query, 200, sort);
  const hasResults = results.length > 0 && query.length >= 2;
  const showDropdown = dropdownOpen && hasResults;

  const commitToken = useCallback(
    (token: string) => {
      const trimmed = cleanRecipient(token);
      if (!trimmed) return;
      if (tokens.includes(trimmed)) {
        setInputValue("");
        setDropdownOpen(false);
        setSelectedIndex(0);
        return;
      }
      onChange(serializeRecipients([...tokens, trimmed]));
      setInputValue("");
      setDropdownOpen(false);
      setSelectedIndex(0);
    },
    [tokens, onChange],
  );

  const removeToken = useCallback(
    (index: number) => {
      onChange(serializeRecipients(tokens.filter((_, i) => i !== index)));
    },
    [tokens, onChange],
  );

  /** A chip back to text in the field, to fix a typo; text already typed is committed first. */
  const editToken = useCallback(
    (index: number) => {
      const rest = tokens.filter((_, i) => i !== index);
      const pending = cleanRecipient(inputValue);
      if (pending && !rest.includes(pending)) rest.push(pending);
      onChange(serializeRecipients(rest));
      setInputValue(tokens[index]);
      setDropdownOpen(true);
      setSelectedIndex(0);
      containerRef.current?.querySelector("input")?.focus();
    },
    [tokens, inputValue, onChange],
  );

  const selectSuggestion = useCallback(
    (item: { email: string; name?: string }) => {
      const formatted =
        item.name ? `${item.name} <${item.email}>` : item.email;
      commitToken(formatted);
    },
    [commitToken],
  );

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === "ArrowDown" && showDropdown) {
        e.preventDefault();
        setSelectedIndex((i) => Math.min(i + 1, results.length - 1));
        return;
      }
      if (e.key === "ArrowUp" && showDropdown) {
        e.preventDefault();
        setSelectedIndex((i) => Math.max(i - 1, 0));
        return;
      }
      if ((e.key === "Enter" || e.key === "Tab") && showDropdown) {
        e.preventDefault();
        selectSuggestion(results[selectedIndex].item);
        return;
      }
      if (e.key === "," || e.key === "Enter") {
        if (inputValue.trim()) {
          e.preventDefault();
          commitToken(inputValue);
        }
        return;
      }
      // Backspace in the empty field removes the last chip, as in other mail
      // programs; Left takes it back as text to fix a typo in it.
      if (e.key === "Backspace" && inputValue === "" && tokens.length > 0) {
        removeToken(tokens.length - 1);
        return;
      }
      if (e.key === "ArrowLeft" && inputValue === "" && tokens.length > 0) {
        e.preventDefault();
        editToken(tokens.length - 1);
        return;
      }
      if (e.key === "Escape") {
        setDropdownOpen(false);
      }
    },
    [inputValue, tokens, showDropdown, results, selectedIndex, commitToken, removeToken, editToken, selectSuggestion],
  );

  // Commit pending input and close dropdown on outside click
  useEffect(() => {
    function handleClick(e: MouseEvent) {
      const target = e.target as Node;
      if (dropdownRef.current?.contains(target)) return;
      if (containerRef.current && !containerRef.current.contains(target)) {
        if (inputValue.trim()) commitToken(inputValue);
        setDropdownOpen(false);
      }
    }
    document.addEventListener("mousedown", handleClick);
    return () => document.removeEventListener("mousedown", handleClick);
  }, [inputValue, commitToken]);

  // Place the floating list under the field, within the viewport.
  useLayoutEffect(() => {
    if (!floating || !showDropdown) return;
    const place = () => {
      const box = containerRef.current?.getBoundingClientRect();
      const el = dropdownRef.current;
      if (!box || !el) return;
      const width = 288;
      el.style.top = `${box.bottom + 4}px`;
      el.style.left = `${Math.max(8, Math.min(box.left, window.innerWidth - width - 8))}px`;
      el.style.maxHeight = `${Math.max(120, Math.min(256, window.innerHeight - box.bottom - 12))}px`;
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [floating, showDropdown, tokens.length, results.length]);

  const dropdown = (
      <AnimatePresence>
        {showDropdown && (
        <AnimatedDiv
          ref={dropdownRef}
          variants={dropdownVariants}
          initial="initial"
          animate="animate"
          exit="exit"
          className={cn(
            "w-72 overflow-y-auto rounded-lg border border-border bg-popover shadow-lg",
            floating ? "fixed z-[60]" : "absolute left-0 top-full z-50 mt-1 max-h-64",
          )}
        >
          <div className="sticky top-0 z-10 flex items-center justify-end gap-1 border-b border-border bg-popover px-2 py-1 text-[11px] text-muted-foreground">
            <span className="mr-auto">{t("sort")}</span>
            {(["recent", "az"] as const).map((mode) => (
              <button
                key={mode}
                type="button"
                // mousedown + preventDefault keeps the focus (and the list) in the field
                onMouseDown={(e) => {
                  e.preventDefault();
                  setSort(mode);
                }}
                aria-pressed={sort === mode}
                className={cn(
                  "rounded px-1.5 py-0.5 transition-colors",
                  sort === mode ? "bg-accent font-medium text-foreground" : "hover:text-foreground",
                )}
              >
                {mode === "recent" ? t("recent") : t("az")}
              </button>
            ))}
          </div>
          {results.map((result, idx) => (
            <button
              key={result.item.email}
              type="button"
              onMouseDown={(e) => {
                e.preventDefault();
                selectSuggestion(result.item);
              }}
              className={cn(
                "flex w-full flex-col px-3 py-2 text-left text-sm transition-colors hover:bg-accent",
                idx === selectedIndex && "bg-accent",
              )}
            >
              {result.highlightedName && (
                <span className="flex items-center gap-1.5 font-medium">
                  <HighlightedText html={result.highlightedName} />
                  {result.item.source === "contact" && (
                    <BookUser className="size-3 shrink-0 text-primary" aria-label={t("inContacts")} />
                  )}
                </span>
              )}
              <span className={result.highlightedName ? "text-xs text-muted-foreground" : ""}>
                <HighlightedText html={result.highlightedEmail} />
              </span>
            </button>
          ))}
        </AnimatedDiv>
        )}
      </AnimatePresence>
  );

  return (
    // The chips and the field scroll in their own box (at most a few lines);
    // the suggestions are a sibling of that box, so it does not clip them.
    <div ref={containerRef} className="relative flex min-w-0 flex-1">
    <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1 overflow-y-auto py-1.5 max-h-20">
      {tokens.map((token, i) => (
        <Chip
          key={`${i}-${token}`}
          variant={recipientAddressValid(token) ? "default" : "destructive"}
          onRemove={() => removeToken(i)}
          removeLabel={t("remove", { recipient: token })}
        >
          <button
            type="button"
            className="cursor-text rounded-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-ring"
            title={recipientAddressValid(token) ? t("edit", { recipient: token }) : t("invalid", { recipient: token })}
            aria-label={recipientAddressValid(token) ? t("edit", { recipient: token }) : t("invalid", { recipient: token })}
            onClick={() => editToken(i)}
          >
            {token}
          </button>
        </Chip>
      ))}
      <input
        ref={inputRef}
        type="text"
        value={inputValue}
        onChange={(e) => {
          setInputValue(e.target.value);
          setSelectedIndex(0);
          setDropdownOpen(true);
        }}
        onKeyDown={handleKeyDown}
        onFocus={() => setDropdownOpen(true)}
        placeholder={tokens.length === 0 ? placeholder : undefined}
        className="min-w-[120px] flex-1 bg-transparent py-0.5 text-sm outline-none placeholder:text-muted-foreground/50"
      />
    </div>
      {floating && typeof document !== "undefined" ? createPortal(dropdown, document.body) : dropdown}
    </div>
  );
}
