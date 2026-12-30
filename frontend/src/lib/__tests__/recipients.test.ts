import { describe, expect, it } from "vitest";
import { cleanRecipient, recipientAddressValid } from "../recipients";

describe("cleanRecipient", () => {
  it("turns a mailto link into the address", () => {
    expect(cleanRecipient("mailto:anna@example.com")).toBe("anna@example.com");
    expect(cleanRecipient(" MAILTO:anna@example.com?subject=Hej ")).toBe("anna@example.com");
    expect(cleanRecipient("mailto:anna%2Bnews@example.com")).toBe("anna+news@example.com");
    expect(cleanRecipient("Anna <mailto:anna@example.com>")).toBe("Anna <anna@example.com>");
  });

  it("leaves ordinary recipients alone", () => {
    expect(cleanRecipient("Anna <anna@example.com>")).toBe("Anna <anna@example.com>");
    expect(cleanRecipient("  anna@example.com ")).toBe("anna@example.com");
  });
});

describe("recipientAddressValid", () => {
  it("accepts an address, alone or with a name", () => {
    expect(recipientAddressValid("bob@example.com")).toBe(true);
    expect(recipientAddressValid("Bob <bob@mail.example.com>")).toBe(true);
  });

  it("refuses half-typed text", () => {
    expect(recipientAddressValid("bob@")).toBe(false);
    expect(recipientAddressValid("bob@example")).toBe(false);
    expect(recipientAddressValid("bob example.com")).toBe(false);
    expect(recipientAddressValid("Bob <bob@>")).toBe(false);
  });
});
