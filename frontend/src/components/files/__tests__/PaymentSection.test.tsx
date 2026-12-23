import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiRequestError } from "@/lib/apiErrors";
import { copyText } from "@/lib/clipboard";
import type { PaymentDetails, PaymentItem } from "@/types/docFields";
import { PaymentSection } from "../PaymentSection";

const m = vi.hoisted(() => ({
  save: vi.fn(),
  args: vi.fn(),
  data: { current: undefined as unknown },
  toastSuccess: vi.fn(),
  toastError: vi.fn(),
}));

vi.mock("@/hooks/useDocFields", () => ({
  usePaymentDetails: (...args: unknown[]) => {
    m.args(...args);
    return { data: m.data.current };
  },
  useReadPaymentDetails: () => ({ mutate: m.save, isPending: false }),
}));
vi.mock("sonner", () => ({ toast: { success: m.toastSuccess, error: m.toastError, info: vi.fn() } }));
vi.mock("@/lib/clipboard", () => ({ copyText: vi.fn(async () => true) }));

const item = (over: Partial<PaymentItem>): PaymentItem => ({
  role: "payee",
  value: "",
  copy: "",
  kind: null,
  currency: null,
  bic: null,
  source: "text",
  saved: true,
  other: null,
  ...over,
});

const found = (items: PaymentItem[], strong = true): PaymentDetails => ({ file_id: 7, items, strong });

const INVOICE = [
  item({ role: "due", value: "2026-12-28", copy: "2026-12-28", source: "qr" }),
  item({ role: "amount", value: "1250.00", copy: "1250.00", currency: "SEK", source: "slip" }),
  item({ role: "account", value: "Bankgiro 5050-5056", copy: "5050-5056", kind: "bankgiro", source: "slip" }),
  item({ role: "reference", value: "1234567890128", copy: "1234567890128", kind: "ocr", source: "text" }),
  item({ role: "payee", value: "Example Energy Ltd", copy: "Example Energy Ltd" }),
];

describe("A file's Payment section", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    m.data.current = found(INVOICE);
  });

  it("is not there when nothing is found", () => {
    m.data.current = found([], false);
    const { container } = render(<PaymentSection fileId={7} />);
    expect(container.innerHTML).toBe("");
    m.data.current = undefined;
    render(<PaymentSection fileId={7} />);
    expect(screen.queryByTestId("file-payment")).toBeNull();
  });

  it("lists what was found, each with where it came from and a copy button", async () => {
    render(<PaymentSection fileId={7} />);
    const toggle = screen.getByRole("button", { name: "Payment" });
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByTestId("file-payment-amount-value").textContent).toBe("1,250.00 SEK");
    expect(screen.getByTestId("file-payment-account").textContent).toContain("Bankgiro");
    expect(screen.getByTestId("file-payment-account-value").textContent).toBe("Bankgiro 5050-5056");
    expect(screen.getByTestId("file-payment-reference").textContent).toContain("OCR number");
    expect(screen.getByTestId("file-payment-due").textContent).toContain("QR code");
    expect(screen.getByTestId("file-payment-amount").textContent).toContain("Payment slip");
    // All in their fields already: nothing to save.
    expect(screen.queryByTestId("file-payment-save")).toBeNull();

    // The account's number alone, the amount without grouping.
    fireEvent.click(screen.getByTestId("file-payment-account-copy"));
    await waitFor(() => expect(copyText).toHaveBeenCalledWith("5050-5056"));
    await waitFor(() => expect(m.toastSuccess).toHaveBeenCalledWith("Bankgiro copied"));
    fireEvent.click(screen.getByTestId("file-payment-amount-copy"));
    await waitFor(() => expect(copyText).toHaveBeenCalledWith("1250.00"));
  });

  it("shows an IBAN's BIC on a line of its own", async () => {
    m.data.current = found([
      item({ role: "account", value: "IBAN SE45 5000 0000 0583 9825 7466 (BIC ESSESESS)", copy: "SE4550000000058398257466", kind: "iban", bic: "ESSESESS", source: "qr" }),
    ]);
    render(<PaymentSection fileId={7} />);
    expect(screen.getByTestId("file-payment-account-value").textContent).toBe("IBAN SE45 5000 0000 0583 9825 7466");
    expect(screen.getByTestId("file-payment-bic-value").textContent).toBe("ESSESESS");
    fireEvent.click(screen.getByTestId("file-payment-bic-copy"));
    await waitFor(() => expect(copyText).toHaveBeenCalledWith("ESSESESS"));
  });

  it("names the Nordic and Swiss kinds of accounts and references", () => {
    const kinds: [string, string, string][] = [
      ["account", "no_account", "Account number"],
      ["account", "dk_account", "Reg. and account no."],
      ["account", "fik", "FI creditor"],
      ["account", "dk_giro", "Giro account"],
      ["reference", "kid", "KID"],
      ["reference", "fi_reference", "Finnish reference"],
      ["reference", "qr_reference", "QR reference"],
      ["reference", "fik", "Payment ID"],
      ["reference", "other", "Reference"],
    ];
    for (const [role, kind, label] of kinds) {
      m.data.current = found([item({ role, value: "1234", copy: "1234", kind })]);
      const { unmount } = render(<PaymentSection fileId={7} />);
      expect(screen.getByTestId(`file-payment-${role}`).textContent).toContain(label);
      unmount();
    }
  });

  it("saves weak finds to the fields on request, and tells about a value set by hand", () => {
    m.data.current = found(
      [item({ role: "amount", value: "99.00", copy: "99.00", currency: "SEK", saved: false }), item({ role: "payee", value: "Example Ltd", saved: false, other: "Someone else" })],
      false,
    );
    render(<PaymentSection fileId={7} />);
    expect(screen.getByTestId("file-payment-payee-other").textContent).toBe("The field has “Someone else”, which stays.");
    fireEvent.click(screen.getByTestId("file-payment-save"));
    expect(m.save).toHaveBeenCalledWith({ id: 7, lang: "en" }, expect.anything());
    const { onSuccess, onError } = m.save.mock.calls[0][1];
    onSuccess();
    expect(m.toastSuccess).toHaveBeenCalledWith("Saved to the payment fields");
    onError(new ApiRequestError({ code: "DOC_NO_PAYMENT", message: "None" }, 422));
    expect(m.toastError).toHaveBeenCalledWith("No payment details found in the file.");
  });

  it("is read-only for a share's recipient: their path, no saving, nothing about the fields", () => {
    m.data.current = found([item({ role: "amount", value: "99.00", copy: "99.00", currency: "SEK", saved: false }), item({ role: "payee", value: "Example Ltd", saved: true, other: "Someone else" })], false);
    render(<PaymentSection fileId={7} path="/files/shared-with-me/s1/payment?file=7" readOnly />);
    expect(m.args).toHaveBeenCalledWith(7, "/files/shared-with-me/s1/payment?file=7");
    expect(screen.getByTestId("file-payment-amount-value").textContent).toBe("99.00 SEK");
    expect(screen.getByTestId("file-payment-payee-copy")).toBeTruthy();
    expect(screen.getByTestId("file-payment-payee").textContent).toContain("Text");
    expect(screen.queryByTestId("file-payment-save")).toBeNull();
    expect(screen.queryByTestId("file-payment-payee-other")).toBeNull();
    expect(screen.queryByLabelText("In the file's payment field")).toBeNull();
  });

  it("marks a receipt as paid, with what was paid and its VAT to copy, and nothing to save", async () => {
    m.data.current = {
      ...found(
        [
          item({ role: "paid", value: "199.00", copy: "199.00", currency: "SEK", saved: false }),
          item({ role: "vat", value: "39.80", copy: "39.80", currency: "SEK", saved: false }),
        ],
        false,
      ),
      kind: "receipt",
    };
    render(<PaymentSection fileId={7} />);
    expect(screen.getByTestId("file-payment-marker-paid").textContent).toBe("Paid");
    expect(screen.queryByTestId("file-payment-marker-direct-debit")).toBeNull();
    expect(screen.getByTestId("file-payment-paid-value").textContent).toBe("199.00 SEK");
    expect(screen.getByTestId("file-payment-vat").textContent).toContain("VAT");
    expect(screen.getByTestId("file-payment-vat-value").textContent).toBe("39.80 SEK");
    expect(screen.queryByTestId("file-payment-save")).toBeNull();
    fireEvent.click(screen.getByTestId("file-payment-vat-copy"));
    await waitFor(() => expect(copyText).toHaveBeenCalledWith("39.80"));
    await waitFor(() => expect(m.toastSuccess).toHaveBeenCalledWith("VAT copied"));
  });

  it("marks an invoice paid by direct debit", () => {
    m.data.current = { ...found(INVOICE.slice(0, 2), false), kind: "direct_debit" };
    render(<PaymentSection fileId={7} />);
    expect(screen.getByTestId("file-payment-marker-direct-debit").textContent).toBe("Direct debit");
    expect(screen.queryByTestId("file-payment-marker-paid")).toBeNull();
    expect(screen.getByTestId("file-payment-due")).toBeTruthy();
    expect(screen.getByTestId("file-payment-amount-value").textContent).toBe("1,250.00 SEK");
    expect(screen.queryByTestId("file-payment-account")).toBeNull();
  });

  it("has no marker for an invoice to pay", () => {
    render(<PaymentSection fileId={7} />);
    expect(screen.queryByTestId("file-payment-marker-paid")).toBeNull();
    expect(screen.queryByTestId("file-payment-marker-direct-debit")).toBeNull();
  });

  it("closes, and stays closed for the next file", () => {
    const { unmount } = render(<PaymentSection fileId={7} />);
    fireEvent.click(screen.getByRole("button", { name: "Payment" }));
    expect(screen.queryByTestId("file-payment-amount")).toBeNull();
    unmount();
    render(<PaymentSection fileId={8} />);
    expect(screen.getByRole("button", { name: "Payment" }).getAttribute("aria-expanded")).toBe("false");
  });
});
