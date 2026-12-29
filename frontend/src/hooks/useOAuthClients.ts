"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost } from "@/lib/api";
import { useAuthStore } from "@/stores/useAuthStore";

/**
 * OAuth clients the user makes in Settings → Apps & access for apps that take
 * a client ID and secret rather than registering themselves: Home Assistant's
 * MCP integration (backend crates/mcp/src/oauth.rs, docs/mcp.md "Home Assistant").
 */
export const oauthClientKeys = {
  all: ["oauth-clients"] as const,
  list: (account: string | null) => ["oauth-clients", account] as const,
};

/** A client as listed: never its secret. */
export interface OAuthClient {
  client_id: string;
  client_name: string;
  redirect_uris: string[];
  /** Unix seconds. */
  created_at: number;
  last_used_at: number | null;
  /** The user connected it (signed in from the app). */
  connected: boolean;
}

export interface OAuthClients {
  clients: OAuthClient[];
  /** The MCP address to give the app; null while OAuth is off on the server. */
  mcp_url: string | null;
}

/** A new client, with its secret: in this answer only. */
export interface CreatedOAuthClient {
  client_id: string;
  client_name: string;
  client_secret: string;
  redirect_uris: string[];
  created_at: number;
  mcp_url: string;
}

export function useOAuthClients(enabled = true) {
  const account = useAuthStore((s) => s.activeAccountId);
  return useQuery({
    queryKey: oauthClientKeys.list(account),
    queryFn: () => apiGet<OAuthClients>("/oauth/clients"),
    enabled: !!account && enabled,
  });
}

/** Make a client for Home Assistant; `haUrl` is its own address, for one without My Home Assistant. */
export function useCreateHomeAssistantClient() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (haUrl: string) => apiPost<CreatedOAuthClient>("/oauth/clients/home-assistant", haUrl.trim() ? { ha_url: haUrl.trim() } : {}),
    onSettled: () => qc.invalidateQueries({ queryKey: oauthClientKeys.all }),
  });
}

/** Remove a client, disconnecting the app (its connection goes from the list too). */
export function useDeleteOAuthClient() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (clientId: string) => apiDelete(`/oauth/clients/${encodeURIComponent(clientId)}`),
    onSettled: () => {
      void qc.invalidateQueries({ queryKey: oauthClientKeys.all });
      void qc.invalidateQueries({ queryKey: ["app-tokens"] });
    },
  });
}
