// @vitest-environment node
import { describe, expect, it } from "vitest";
import { readMessage } from "../mime";

describe("an attached message, read for its preview", () => {
  it("has its headers decoded, its HTML, and its own files", () => {
    const raw = [
      "From: =?utf-8?B?SsO2cmc=?= <anna@provider.example>",
      "To: bob@own.example",
      "Date: Wed, 09 Dec 2026 06:42:17 +0000",
      "Subject: =?utf-8?Q?Gr=C3=BC=C3=9Fe?=",
      "  =?utf-8?Q?_aus_K=C3=B6ln?=",
      'Content-Type: multipart/mixed; boundary="M"',
      "",
      "--M",
      "Content-Type: text/html; charset=utf-8",
      "",
      "<p>Hallo</p>",
      "--M",
      'Content-Disposition: attachment; filename="a.txt"',
      "Content-Type: text/plain",
      "",
      "eins",
      "--M--",
    ].join("\r\n");
    const m = readMessage(raw);
    expect([m.from, m.to, m.cc, m.date, m.subject]).toEqual([
      "Jörg <anna@provider.example>",
      "bob@own.example",
      null,
      "Wed, 09 Dec 2026 06:42:17 +0000",
      "Grüße aus Köln",
    ]);
    expect(m.html).toBe("<p>Hallo</p>");
    expect(m.attachments.map((a) => [a.filename, new TextDecoder().decode(a.data)])).toEqual([["a.txt", "eins"]]);
  });

  it("without a Content-Type, its body is the text", () => {
    const m = readMessage("Subject: Hi\r\n\r\nHallo Bob\r\n");
    expect([m.subject, m.text.trim(), m.html]).toEqual(["Hi", "Hallo Bob", null]);
  });
});
