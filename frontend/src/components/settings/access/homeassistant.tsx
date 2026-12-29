"use client";

import { useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import { useServerCapability } from "@/hooks/usePgp";
import {
  useCreateHomeAssistantClient,
  useDeleteOAuthClient,
  useOAuthClients,
  type CreatedOAuthClient,
  type OAuthClient,
} from "@/hooks/useOAuthClients";
import { useTranslations } from "@/lib/i18n";
import { formatDate } from "../format";
import { SettingsBlock, SettingsSection } from "../SettingsUi";
import { CopyField, caldavUrl } from "./dav";

/** The element id of the Home Assistant section (Settings search, the Give access chooser). */
export const HOME_ASSISTANT_TARGET = "setting-home-assistant";

/**
 * Settings → Apps & access → Home Assistant: its Model Context Protocol
 * integration takes Rave's MCP address and, as Rave asks it to sign in, a
 * client ID and secret, which the user makes here (the secret is shown once).
 * Then they sign in to Rave from Home Assistant and pick the scopes. Below it,
 * Rave's CalDAV address for HA's CalDAV integration (calendars; Rave's CalDAV
 * server offers no tasks), which signs in with an app password for calendars.
 */
export function HomeAssistantSection({ onAppPassword }: { onAppPassword?: () => void }) {
  const t = useTranslations("settings.homeAssistant");
  const oauth = useServerCapability("mcp_oauth", false);
  const caldav = useServerCapability("calendar_dav", false);
  const clients = useOAuthClients(oauth);
  const create = useCreateHomeAssistantClient();
  const remove = useDeleteOAuthClient();
  const [haUrl, setHaUrl] = useState("");
  const [created, setCreated] = useState<CreatedOAuthClient | null>(null);

  const mcpUrl = created?.mcp_url ?? clients.data?.mcp_url ?? null;
  const list = clients.data?.clients ?? [];

  const submit = (e: FormEvent) => {
    e.preventDefault();
    create.mutate(haUrl, {
      onSuccess: (client) => {
        setCreated(client);
        setHaUrl("");
      },
      onError: (err) => toast.error(t("createFailed", { error: err.message })),
    });
  };

  const removeClient = async (client: OAuthClient) => {
    if (!(await confirmDialog({ message: t("confirmRemove"), confirmLabel: t("remove"), destructive: true }))) return;
    remove.mutate(client.client_id, {
      onSuccess: () => {
        if (created?.client_id === client.client_id) setCreated(null);
        toast.success(t("removed"));
      },
      onError: (err) => toast.error(t("removeFailed", { error: err.message })),
    });
  };

  return (
    <SettingsSection id={HOME_ASSISTANT_TARGET} title={t("title")} description={t("description")}>
      {!oauth && (
        <p className="p-4 text-sm text-muted-foreground" data-testid="ha-oauth-off">
          {t("oauthOff")}
        </p>
      )}
      {oauth && (
        <SettingsBlock>
          {mcpUrl && <CopyField label={t("serverUrl")} value={mcpUrl} testId="ha-mcp-url" />}
          {created ? (
            <div className="space-y-3" data-testid="ha-created">
              <CopyField label={t("clientId")} value={created.client_id} testId="ha-client-id" />
              <CopyField label={t("clientSecret")} value={created.client_secret} testId="ha-client-secret" />
              <p className="text-xs font-medium text-amber-700 dark:text-amber-400">{t("shownOnce")}</p>
              <Button variant="outline" size="sm" onClick={() => setCreated(null)}>
                {t("done")}
              </Button>
            </div>
          ) : (
            <form className="space-y-2" onSubmit={submit} data-testid="ha-form">
              <label className="block text-sm font-medium" htmlFor="ha-address">
                {t("haAddress")}
              </label>
              <p className="text-xs text-muted-foreground">{t("haAddressHint")}</p>
              <Input
                id="ha-address"
                type="url"
                inputMode="url"
                autoComplete="off"
                placeholder="http://homeassistant.local:8123"
                value={haUrl}
                onChange={(e) => setHaUrl(e.target.value)}
              />
              <Button type="submit" size="sm" disabled={create.isPending} data-testid="ha-create">
                {t("create")}
              </Button>
            </form>
          )}
          <ol className="list-decimal space-y-1 pl-5 text-xs text-muted-foreground" data-testid="ha-steps">
            <li>{t("step1")}</li>
            <li>{t("step2")}</li>
            <li>{t("step3")}</li>
          </ol>
        </SettingsBlock>
      )}
      {list.map((client) => (
        <div key={client.client_id} className="flex flex-wrap items-center gap-3 p-4" data-testid="ha-client">
          <div className="min-w-0 flex-1">
            <div className="text-sm font-medium">{client.client_name}</div>
            <div className="truncate text-xs text-muted-foreground">
              {t("made", { date: formatDate(client.created_at) })} · {client.connected ? t("connected") : t("notConnected")}
            </div>
            <code className="block truncate font-mono text-xs text-muted-foreground">{client.client_id}</code>
          </div>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void removeClient(client)}
            disabled={remove.isPending && remove.variables === client.client_id}
            aria-label={t("removeNamed", { id: client.client_id })}
          >
            {t("remove")}
          </Button>
        </div>
      ))}
      {caldav && (
        <SettingsBlock label={t("caldavTitle")}>
          <CopyField label={t("caldavUrl")} value={caldavUrl()} testId="ha-caldav-url" />
          <p className="text-xs text-muted-foreground">{t("caldavHint")}</p>
          {onAppPassword && (
            <Button variant="outline" size="sm" onClick={onAppPassword} data-testid="ha-app-password">
              {t("caldavAppPassword")}
            </Button>
          )}
        </SettingsBlock>
      )}
    </SettingsSection>
  );
}
