import { fireEvent, screen, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { renderWithIntl, setTestLocale } from "@/test/intl";
import { UnsubscribeButton } from "../ReadingPane/UnsubscribeButton";
import { AddressList } from "../ReadingPane/AddressComponents";
import { buildForwardBody, buildForwardBodyHtml, buildReplyQuoteText } from "@/lib/email-utils";
import type { MessageDetail } from "@/types/message";

const listMail = {
  uid: 1,
  folder_id: "x",
  folder_name: "INBOX",
  subject: "News",
  from_address: "news@example.com",
  from_name: "Example News",
  to_addresses: [],
  cc_addresses: [],
  date: "",
  flags: [],
  has_attachments: false,
  html: null,
  text: "hi",
  raw_headers: "",
  unsubscribe: { one_click: true, http: "https://e.example/u", mailto: null },
  attachments: [],
  thread: [],
  email_theme: null,
  pgp_status: null,
} as unknown as MessageDetail;

describe("reader in Swedish", () => {
  it("asks to unsubscribe in Swedish", () => {
    renderWithIntl(
      <QueryClientProvider client={new QueryClient()}>
        <UnsubscribeButton message={listMail} />
      </QueryClientProvider>,
      { locale: "sv" },
    );
    fireEvent.click(screen.getByRole("button", { name: "Avsluta prenumeration" }));
    const dialog = screen.getByRole("alertdialog");
    expect(within(dialog).getByText("Avsluta prenumerationen på Example News?")).toBeTruthy();
    expect(within(dialog).getByText("Avsändaren ombeds ta bort dig från listan.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Avbryt" })).toBeTruthy();
  });

  it("counts the other recipients in Swedish", () => {
    const addresses = Array.from({ length: 7 }, (_, i) => ({ name: null, address: `p${i}@example.com` }));
    renderWithIntl(
      <QueryClientProvider client={new QueryClient()}>
        <AddressList addresses={addresses} />
      </QueryClientProvider>,
      { locale: "sv" },
    );
    expect(screen.getByRole("button", { name: "+ 2 till" })).toBeTruthy();
  });

  it("writes the quote line and forward header in the language shown", () => {
    const date = "2026-12-03T14:05:00";
    expect(buildReplyQuoteText("hej", "anna@example.com", date)).toMatch(/^On .+, anna@example\.com wrote:\n> hej$/);
    setTestLocale("sv");
    expect(buildReplyQuoteText("hej", "anna@example.com", date)).toBe("Den 3 dec. 2026 14:05 skrev anna@example.com:\n> hej");
    const fwd = buildForwardBody("text", "anna@example.com", date, "Möte", "bo@example.com");
    expect(fwd).toContain("---------- Vidarebefordrat meddelande ----------");
    expect(fwd).toContain("Från: anna@example.com\nDatum: 3 dec. 2026 14:05\nÄmne: Möte\nTill: bo@example.com");
  });

  it("forwards HTML with the header and the message, no rule between them", () => {
    const fwd = buildForwardBodyHtml("<p>Hallo</p>", "anna@example.com", "2026-12-03T14:05:00", "Möte", "bo@example.com");
    expect(fwd).not.toContain("<hr");
    expect(fwd.endsWith("Till: bo@example.com</p><p>Hallo</p>") || fwd.endsWith("To: bo@example.com</p><p>Hallo</p>")).toBe(true);
  });
});
