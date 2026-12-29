import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { answerConfirm } from "@/test/confirm";
import { HomeAssistantSection } from "../access/homeassistant";

const MCP = "https://mail.example.com/api/mcp";

const h = vi.hoisted(() => ({
  caps: new Set<string>(),
  clients: [] as unknown[],
  mcpUrl: null as string | null,
  create: vi.fn(),
  remove: vi.fn(),
}));

vi.mock("@/hooks/useOAuthClients", () => ({
  useOAuthClients: () => ({ data: { clients: h.clients, mcp_url: h.mcpUrl }, isLoading: false, isError: false }),
  useCreateHomeAssistantClient: () => ({ mutate: h.create, isPending: false }),
  useDeleteOAuthClient: () => ({ mutate: h.remove, isPending: false, variables: undefined }),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => h.caps.has(cap) }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const now = Math.floor(Date.now() / 1000);

describe("HomeAssistantSection", () => {
  beforeEach(() => {
    h.caps = new Set(["mcp", "mcp_oauth", "calendar_dav"]);
    h.clients = [];
    h.mcpUrl = MCP;
    h.create.mockReset();
    h.remove.mockReset();
  });

  it("shows the server URL and the steps, then the client ID and the secret once", () => {
    render(<HomeAssistantSection />);
    expect(screen.getByTestId("ha-mcp-url").textContent).toBe(MCP);
    expect(screen.getByTestId("ha-steps").textContent).toMatch(/Model Context Protocol/);
    expect(screen.queryByTestId("ha-client-secret")).toBeNull();

    fireEvent.change(screen.getByLabelText(/Home Assistant's address/), { target: { value: "http://homeassistant.local:8123" } });
    fireEvent.click(screen.getByTestId("ha-create"));
    expect(h.create).toHaveBeenCalledWith("http://homeassistant.local:8123", expect.anything());
    act(() =>
      h.create.mock.calls[0][1].onSuccess({
        client_id: "rvc_abc",
        client_name: "Home Assistant",
        client_secret: "s3cret-value",
        redirect_uris: ["https://my.home-assistant.io/redirect/oauth"],
        created_at: now,
        mcp_url: MCP,
      }),
    );
    expect(screen.getByTestId("ha-client-id").textContent).toBe("rvc_abc");
    expect(screen.getByTestId("ha-client-secret").textContent).toBe("s3cret-value");
    expect(screen.getByText(/shown only once/)).toBeDefined();
    expect(screen.getAllByRole("button", { name: /^Copy: / }).length).toBeGreaterThanOrEqual(3);

    // Done hides the secret for good.
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(screen.queryByTestId("ha-client-secret")).toBeNull();
    expect(screen.getByTestId("ha-form")).toBeDefined();
  });

  it("lists the clients made, whether connected, and removes one after confirming", async () => {
    h.clients = [
      { client_id: "rvc_one", client_name: "Home Assistant", redirect_uris: [], created_at: now - 86_400, last_used_at: now, connected: true },
      { client_id: "rvc_two", client_name: "Home Assistant", redirect_uris: [], created_at: now, last_used_at: null, connected: false },
    ];
    render(<HomeAssistantSection />);
    const rows = screen.getAllByTestId("ha-client");
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toMatch(/connected/);
    expect(rows[1].textContent).toMatch(/not connected yet/);
    expect(document.body.textContent).not.toMatch(/secret-/);
    fireEvent.click(screen.getByRole("button", { name: "Remove rvc_two" }));
    expect(await answerConfirm("Cancel")).toMatch(/disconnected/);
    expect(h.remove).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Remove rvc_two" }));
    await answerConfirm("Remove");
    expect(h.remove).toHaveBeenCalledWith("rvc_two", expect.anything());
  });

  it("says OAuth is off instead of offering a client, and still shows CalDAV for calendars", () => {
    h.caps = new Set(["mcp", "calendar_dav"]);
    const onAppPassword = vi.fn();
    render(<HomeAssistantSection onAppPassword={onAppPassword} />);
    expect(screen.getByTestId("ha-oauth-off").textContent).toMatch(/MCP_OAUTH_ENABLED/);
    expect(screen.queryByTestId("ha-create")).toBeNull();
    expect(screen.queryByTestId("ha-mcp-url")).toBeNull();
    expect(screen.getByTestId("ha-caldav-url").textContent).toMatch(/\/dav\/$/);
    expect(screen.getByText(/into calendar entities/)).toBeDefined();
    fireEvent.click(screen.getByTestId("ha-app-password"));
    expect(onAppPassword).toHaveBeenCalled();
  });

  it("leaves CalDAV out where the server has no CalDAV", () => {
    h.caps = new Set(["mcp", "mcp_oauth"]);
    render(<HomeAssistantSection />);
    expect(screen.queryByTestId("ha-caldav-url")).toBeNull();
  });
});
