"use client";

import { useState } from "react";
import { ArrowDown, ArrowUp, Plus, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useTags } from "@/hooks/useTags";
import { useSavedSearches } from "@/hooks/useSavedSearches";
import { sourceLabel, useFolderSources } from "@/hooks/useFolderSources";
import { useTranslations } from "@/lib/i18n";
import { MAX_INBOX_SECTIONS, type InboxSectionKind, type InboxSectionSetting } from "@/lib/inboxSections";
import { inputClass, selectClass } from "./SettingsUi";

type Option = { id: string; label: string };

/**
 * The sections of the inbox type Sections (Settings → Reading): up to four,
 * each a saved search, a tag or an account, with a name of its own or none,
 * in the order shown. Each change is saved at once (a name when its field is
 * left).
 */
export function InboxSectionsEditor({
  sections,
  onChange,
}: {
  sections: InboxSectionSetting[];
  onChange: (sections: InboxSectionSetting[]) => void;
}) {
  const t = useTranslations("settings.reading");
  const tf = useTranslations("folderTree");
  const tc = useTranslations("common");
  const { data: searches } = useSavedSearches();
  const { data: tags } = useTags();
  const { data: sources } = useFolderSources("INBOX", true);

  const options: Record<InboxSectionKind, Option[]> = {
    search: (searches ?? []).map((s) => ({ id: String(s.id), label: s.name })),
    tag: (tags?.tags ?? []).map((x) => ({ id: x.id, label: x.name })),
    account: [
      ...(sources?.accounts ?? []).map((a) => ({ id: String(a.id), label: sourceLabel(String(a.id), sources, tf("otherMail")) ?? a.name })),
      { id: "direct", label: tf("otherMail") },
    ],
  };
  const kindLabels: Record<InboxSectionKind, string> = {
    search: t("sectionKindSearch"),
    tag: t("sectionKindTag"),
    account: t("sectionKindAccount"),
  };
  const kinds: InboxSectionKind[] = ["search", "tag", "account"];

  const set = (i: number, patch: Partial<InboxSectionSetting>) =>
    onChange(sections.map((s, k) => (k === i ? { ...s, ...patch } : s)));
  const move = (i: number, by: -1 | 1) => {
    const next = [...sections];
    [next[i], next[i + by]] = [next[i + by], next[i]];
    onChange(next);
  };
  const add = () => {
    const kind = kinds.find((k) => options[k].length > 0) ?? "account";
    onChange([...sections, { kind, id: options[kind][0]?.id ?? "direct", name: "" }]);
  };

  return (
    <div className="-mt-2 flex flex-col gap-2 px-4 pb-4" data-testid="inbox-sections-editor">
      {sections.length === 0 && <p className="text-xs text-muted-foreground">{t("inboxSectionsNone")}</p>}
      {sections.map((s, i) => {
        const choices = options[s.kind];
        // A search, tag or account removed since: still listed, so the row says what it was set to.
        const known = choices.some((o) => o.id === s.id);
        const shown = known ? choices : [{ id: s.id, label: "…" }, ...choices];
        return (
          <div key={i} className="flex flex-wrap items-center gap-2" data-testid="inbox-section-setting">
            <span className="w-4 text-xs tabular-nums text-muted-foreground">{i + 1}</span>
            <select
              aria-label={t("sectionKind", { n: i + 1 })}
              value={s.kind}
              onChange={(e) => {
                const kind = e.target.value as InboxSectionKind;
                const first = options[kind][0];
                if (first) set(i, { kind, id: first.id });
              }}
              className={selectClass}
            >
              {kinds.map((k) => (
                <option key={k} value={k} disabled={options[k].length === 0}>
                  {kindLabels[k]}
                </option>
              ))}
            </select>
            <select
              aria-label={t("sectionTarget", { n: i + 1 })}
              value={s.id}
              onChange={(e) => set(i, { id: e.target.value })}
              className={selectClass}
            >
              {shown.map((o) => (
                <option key={o.id} value={o.id}>
                  {o.label}
                </option>
              ))}
            </select>
            <SectionName
              key={`${i}:${s.name}`}
              value={s.name}
              label={t("sectionName", { n: i + 1 })}
              placeholder={t("sectionNamePlaceholder")}
              onSave={(name) => name !== s.name && set(i, { name })}
            />
            <div className="flex items-center">
              <Button variant="ghost" size="icon-sm" aria-label={t("sectionUp")} disabled={i === 0} onClick={() => move(i, -1)}>
                <ArrowUp className="size-4" />
              </Button>
              <Button variant="ghost" size="icon-sm" aria-label={t("sectionDown")} disabled={i === sections.length - 1} onClick={() => move(i, 1)}>
                <ArrowDown className="size-4" />
              </Button>
              <Button variant="ghost" size="icon-sm" aria-label={tc("remove")} onClick={() => onChange(sections.filter((_, k) => k !== i))}>
                <X className="size-4" />
              </Button>
            </div>
          </div>
        );
      })}
      <div>
        <Button variant="outline" size="sm" disabled={sections.length >= MAX_INBOX_SECTIONS} onClick={add} data-testid="inbox-section-add">
          <Plus className="size-4" /> {t("sectionAdd")}
        </Button>
      </div>
      <p className="text-xs text-muted-foreground">{t("inboxSectionsHint", { max: MAX_INBOX_SECTIONS })}</p>
    </div>
  );
}

/** A section's own name, saved when the field is left or Enter is pressed. */
function SectionName({ value, label, placeholder, onSave }: { value: string; label: string; placeholder: string; onSave: (name: string) => void }) {
  const [draft, setDraft] = useState(value);
  return (
    <input
      type="text"
      aria-label={label}
      placeholder={placeholder}
      value={draft}
      maxLength={60}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => onSave(draft.trim())}
      onKeyDown={(e) => {
        if (e.key === "Enter") onSave(draft.trim());
      }}
      className={`${inputClass} w-40`}
    />
  );
}
