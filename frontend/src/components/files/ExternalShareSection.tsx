"use client";

import { useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Loader2, Mail, Tag as TagIcon, UserRoundPlus } from "lucide-react";
import { LocalLinkNote } from "@/components/shared/LocalLinkNote";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { useExternalPeople, useInviteExternal, useSetShareFields, useSetShareTags } from "@/hooks/useExternalPeople";
import { useRemoveShare } from "@/hooks/useFileSharing";
import { useTags } from "@/hooks/useTags";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import type { ShareEntry } from "@/types/files";
import type { InviteMailError, Person } from "@/types/externalPeople";

/**
 * *Share with someone outside Rave* in a file's or folder's Share dialog:
 * a name and an address make (or reuse) a Files-only account for them, share
 * the item read-only and mail them a link to choose a password. Each such
 * share lists the tags they may set on its files (none unless picked here).
 */
export function ExternalShareSection({ item, shares }: { item: { id: number; name: string }; shares: ShareEntry[] }) {
  const t = useTranslations("files.external");
  const invite = useInviteExternal();
  const people = useExternalPeople(shares.length > 0);
  const remove = useRemoveShare();
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");

  const submit = (e: FormEvent) => {
    e.preventDefault();
    invite.mutate(
      { id: item.id, name: name.trim(), email: email.trim() },
      {
        onSuccess: (r) => {
          setName("");
          setEmail("");
          if (r.sent) toast.success(t("invited", { email: r.person.email }));
          // Shared, not mailed: say why, and keep it up long enough to read.
          else toast.warning(t("notSent", { email: r.person.email, reason: mailReason(r.mailError) }), { duration: 20_000 });
        },
        onError: (err) => toast.error(errorMessage(err)),
      },
    );
  };

  const mailReason = (e: InviteMailError | undefined): string => {
    if (e?.code === "FILES_EXTERNAL_NO_SENDER") return t("mailReason.noSender");
    const detail = e?.detail?.trim().replace(/[.\s]+$/, "");
    return detail || t("mailReason.failed");
  };

  const personOf = (login: string): Person | undefined => people.data?.people.find((p) => p.email === login);

  return (
    <section aria-labelledby="share-external" data-testid="share-external">
      <h3 id="share-external" className="text-sm font-semibold">{t("title")}</h3>
      <p className="mb-2 text-xs text-muted-foreground">{t("hint")}</p>
      <LocalLinkNote kind="external" className="mb-2" />
      <form onSubmit={submit} className="grid gap-2 sm:grid-cols-[1fr_1fr_auto]">
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("name")} aria-label={t("name")} maxLength={200} data-testid="share-external-name" />
        <Input
          type="email"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          placeholder={t("email")}
          aria-label={t("email")}
          autoComplete="off"
          data-testid="share-external-email"
        />
        <Button type="submit" disabled={invite.isPending || !name.trim() || !email.includes("@")} data-testid="share-external-invite">
          {invite.isPending ? <Loader2 className="size-4 animate-spin" /> : <UserRoundPlus className="size-4" />}
          {t("invite")}
        </Button>
      </form>
      {shares.length > 0 && (
        <ul className="mt-3 divide-y divide-border" data-testid="share-external-list">
          {shares.map((s) => {
            const p = personOf(s.login);
            const theirs = p?.shares.find((x) => x.id === s.id);
            return (
              <li key={s.id} className="py-2" data-testid="share-external-row">
                <div className="flex items-center gap-2">
                  <Mail className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm">{p ? `${p.name} <${s.login}>` : s.login}</span>
                    {p && <span className="block text-xs text-muted-foreground">{t(`status.${p.status}`)}</span>}
                  </span>
                  <Button variant="ghost" size="sm" disabled={remove.isPending} onClick={() => remove.mutate(s.id)}>
                    {t("stopSharing")}
                  </Button>
                </div>
                <AllowedTags share={s.id} chosen={theirs?.tag_ids ?? []} />
                {theirs && <ShowFields share={s.id} shown={theirs.show_fields} />}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

/** The owner's tags, each a toggle: may the person set it on files of this share? */
export function AllowedTags({ share, chosen }: { share: string; chosen: string[] }) {
  const t = useTranslations("files.external");
  const tags = useTags();
  const set = useSetShareTags();
  const all = tags.data?.tags ?? [];
  if (all.length === 0) return null;
  const toggle = (id: string) => {
    const next = chosen.includes(id) ? chosen.filter((x) => x !== id) : [...chosen, id];
    set.mutate({ share, tagIds: next }, { onError: (err) => toast.error(errorMessage(err)) });
  };
  return (
    <div className="mt-1 flex flex-wrap items-center gap-1 pl-6" data-testid="share-external-tags">
      <TagIcon className="size-3 text-muted-foreground" aria-hidden />
      <span className="mr-1 text-xs text-muted-foreground">{t("tagsMaySet")}</span>
      {all.map((tag) => {
        const on = chosen.includes(tag.id);
        return (
          <button
            key={tag.id}
            type="button"
            aria-pressed={on}
            disabled={set.isPending}
            onClick={() => toggle(tag.id)}
            className={`rounded-full border px-2 py-0.5 text-xs ${on ? "border-primary bg-primary/10 text-foreground" : "border-border text-muted-foreground"}`}
          >
            {tag.name}
          </button>
        );
      })}
    </div>
  );
}

/** May the person see the document fields (date, correspondent, type, ASN, custom fields) of this share's files? */
export function ShowFields({ share, shown }: { share: string; shown: boolean }) {
  const t = useTranslations("files.external");
  const set = useSetShareFields();
  const id = `share-fields-${share}`;
  return (
    <div className="mt-1 flex items-center gap-2 pl-6" data-testid="share-external-fields">
      <Switch
        checked={shown}
        disabled={set.isPending}
        aria-labelledby={id}
        onChange={(show) => set.mutate({ share, show }, { onError: (err) => toast.error(errorMessage(err)) })}
      />
      <span className="min-w-0">
        <span id={id} className="block text-xs">{t("showFields")}</span>
        <span className="block text-xs text-muted-foreground">{t("showFieldsHint")}</span>
      </span>
    </div>
  );
}
