import { fireEvent, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { AddAccountForm } from "../AddAccountForm";
import type { AccountsContext } from "../model";

const api = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn(), put: vi.fn(), del: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiGet: api.get, apiPost: api.post, apiPut: api.put, apiDelete: api.del }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const ctx: AccountsContext = {
  fetchEnabled: true,
  identitySmtp: false,
  lmtp: false,
  allowPlain: false,
  oauth: [],
  googleConfigured: false,
  spamScan: false,
  smtpDefault: false,
  identities: [],
};

const outlook = {
  server: { source: "provider", host: "outlook.office365.com", port: 993, security: "tls", username: "alice@outlook.com" },
  provider: "microsoft",
  hint: "oauth",
};

async function lookUpOutlook(oauth: string[]) {
  renderWithIntl(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <AddAccountForm ctx={{ ...ctx, oauth }} onDone={() => undefined} />
    </QueryClientProvider>,
  );
  fireEvent.change(screen.getByPlaceholderText("you@example.com"), { target: { value: "alice@outlook.com" } });
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
}

describe("AddAccountForm: Outlook.com's sign-in", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    api.get.mockImplementation((path: string) =>
      Promise.resolve(path.startsWith("/fetch-accounts/autoconfig") ? outlook : { accounts: [], lmtp: false, allow_plain: false, oauth: [], capabilities: [] }),
    );
  });

  it("says the admin has to set up Sign in with Microsoft when this server does not offer it", async () => {
    await lookUpOutlook([]);
    expect(await screen.findByText(/not set up on this server/)).toBeTruthy();
    expect(screen.getByRole("link", { name: "how to set it up" }).getAttribute("href")).toMatch(/docs\/other-accounts#sign-in-with-google--microsoft-oauth-20$/);
  });

  it("offers the button, without the setup hint, when it is set up", async () => {
    await lookUpOutlook(["microsoft"]);
    expect(await screen.findByRole("button", { name: /Sign in with Microsoft/ })).toBeTruthy();
    expect(screen.queryByText(/not set up on this server/)).toBeNull();
  });
});
