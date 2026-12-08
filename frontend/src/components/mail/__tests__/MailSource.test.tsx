import { render, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement, type ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { FetchAccount } from "@/hooks/useFetchAccounts";
import { useAuthStore } from "@/stores/useAuthStore";

const { mockApiGet } = vi.hoisted(() => ({ mockApiGet: vi.fn() }));
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  apiGet: mockApiGet,
}));

import { MailSourceIcon, MailSourceLine } from "../MailSource";

const account = (over: Partial<FetchAccount>): FetchAccount =>
  ({
    id: 1,
    name: "Gmail",
    host: "imap.gmail.com",
    port: 993,
    security: "tls",
    username: "anna@gmail.com",
    auth: "google",
    enabled: true,
    ...over,
  }) as FetchAccount;

const ACCOUNTS = [account({}), account({ id: 2, name: "Work Ü", host: "imap.work.example", username: "anna@work.example", auth: "password" })];

vi.mock("@/hooks/usePgp", () => ({ useServerCapability: () => false }));

/** With the inbox's per-account entries switched off (the default: on). */
function renderIt(node: ReactNode, inboxByAccount = false) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["display-preferences"], { inbox_by_account: inboxByAccount });
  return render(createElement(QueryClientProvider, { client }, node));
}

describe("which account a message came through, with the inbox not split by account", () => {
  beforeEach(() => {
    useAuthStore.setState({ accounts: [{ id: "a1", email: "anna@here.example", imapHost: "", smtpHost: "" }], activeAccountId: "a1" });
    mockApiGet.mockReset();
    mockApiGet.mockImplementation((path: string) =>
      path === "/fetch-accounts" ? Promise.resolve({ accounts: ACCOUNTS, lmtp: true, allow_plain: false, oauth: [] }) : new Promise(() => {}),
    );
  });

  it("in the list: the account's icon, named in its tooltip", async () => {
    renderIt(createElement(MailSourceIcon, { fetchedFrom: "Gmail" }));
    const icon = await screen.findByTestId("mail-source");
    expect(icon.getAttribute("title")).toBe("Came through Gmail (anna@gmail.com)");
    expect(icon.querySelector('[data-provider="google"]')).not.toBeNull();
  });

  it("finds an account by the name the header carries (non-ASCII as ?)", async () => {
    renderIt(createElement(MailSourceLine, { fetchedFrom: "Work ?" }));
    const line = await screen.findByTestId("mail-source-line");
    await screen.findByText("Work Ü");
    expect(line.getAttribute("title")).toBe("Came through Work Ü (anna@work.example)");
    expect(line.querySelector('[data-provider="generic"]')).not.toBeNull();
    expect(line.textContent).toContain("viaWork Ü");
  });

  it("in the reading pane: the name it had when the account is gone", async () => {
    renderIt(createElement(MailSourceLine, { fetchedFrom: "Old account" }));
    await vi.waitFor(() => expect(mockApiGet).toHaveBeenCalledWith("/fetch-accounts"));
    const line = await screen.findByTestId("mail-source-line");
    expect(line.getAttribute("title")).toBe("Came through Old account");
    expect(line.textContent).toContain("viaOld account");
  });

  it("nothing for mail that came directly, and no request for it", () => {
    const { container } = renderIt(
      createElement("div", null, createElement(MailSourceIcon, { fetchedFrom: null }), createElement(MailSourceLine, { fetchedFrom: null })),
    );
    expect(container.textContent).toBe("");
    expect(mockApiGet).not.toHaveBeenCalled();
  });

  it("nothing while the inbox shows its accounts (the default): those entries say it there", async () => {
    const { container } = renderIt(
      createElement("div", null, createElement(MailSourceIcon, { fetchedFrom: "Gmail" }), createElement(MailSourceLine, { fetchedFrom: "Gmail" })),
      true,
    );
    expect(container.textContent).toBe("");
    expect(mockApiGet).not.toHaveBeenCalledWith("/fetch-accounts");
  });

  it("no icon in the list for an account that is gone", async () => {
    renderIt(createElement(MailSourceIcon, { fetchedFrom: "Old account" }));
    await vi.waitFor(() => expect(mockApiGet).toHaveBeenCalledWith("/fetch-accounts"));
    expect(screen.queryByTestId("mail-source")).toBeNull();
  });
});
