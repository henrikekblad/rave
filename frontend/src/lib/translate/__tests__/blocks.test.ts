import { describe, expect, it } from "vitest";
import { htmlBlocks, textBlocks } from "../blocks";
import { batches, translateMessage } from "../run";
import type { Translator } from "../engine";

/** An engine that upper-cases the text and keeps the placeholder tags where they are. */
const upper = (s: string) => s.replace(/(^|>)([^<]*)/g, (_m, a: string, b: string) => a + b.toUpperCase());

function fakeTranslator(batchChars = 10_000): Translator & { calls: string[][] } {
  const calls: string[][] = [];
  return {
    calls,
    batchChars,
    batchTexts: 50,
    translate: async (texts, html) => {
      calls.push(texts);
      return texts.map((t) => (html ? upper(t) : t.toUpperCase()));
    },
  };
}

describe("htmlBlocks", () => {
  it("cuts a message into blocks of text with placeholders for its inline elements", () => {
    const m = htmlBlocks(
      '<p>Hello <a href="https://example.com/x" style="color:red">my friend</a>, <b>see</b> you.</p><ul><li>one</li><li>two</li></ul><table><tr><td>cell</td></tr></table><pre>code here</pre>',
    );
    expect(m.blocks.map((b) => b.source)).toEqual(['Hello <b data-t="0">my friend</b>, <b data-t="1">see</b> you.', "one", "two", "cell"]);
    expect(m.blocks.every((b) => b.html)).toBe(true);
  });

  it("puts the translation back with the message's own links and formatting", async () => {
    const out = await translateMessage(
      {
        html: '<p>Hello <a href="https://example.com/x" style="color:red">my friend</a>, <b>see</b> you.</p><ul><li>one</li></ul><pre>code here</pre>',
        text: null,
      },
      fakeTranslator(),
      () => {},
    );
    expect(out.html).toContain('<a href="https://example.com/x" style="color:red">MY FRIEND</a>');
    expect(out.html).toContain("<b>SEE</b>");
    expect(out.html).toContain("<li>ONE</li>");
    expect(out.html).toContain("<pre>code here</pre>");
    expect(out.html).not.toContain("data-t");
  });

  it("follows the engine's order and uses no markup of its own", () => {
    const m = htmlBlocks('<p>Hi <a href="https://example.com/a">Anna</a> and <i>Bob</i></p>');
    m.blocks[0].apply('<b data-t="1">Bob</b> und <b data-t="0">Anna</b><script>alert(1)</script><img src=x onerror="alert(2)"><b data-t="0">again</b>');
    const html = m.html();
    expect(html).toContain('<p><i>Bob</i> und <a href="https://example.com/a">Anna</a>alert(1)again</p>');
    expect(html).not.toMatch(/<script|onerror|<img/);
  });

  it("keeps text escaped and spaces around blocks", () => {
    const m = htmlBlocks("<div>\n  Tom &amp; Jerry &lt;3\n</div>");
    expect(m.blocks[0].source).toBe("Tom &amp; Jerry &lt;3");
    m.blocks[0].apply("Tom &amp; Jerry &lt;3 <3");
    expect(m.html()).toContain("<div>\n  Tom &amp; Jerry &lt;3 &lt;3\n</div>");
  });

  it("makes blocks of the text between block elements, and skips what has no letters or asks not to be translated", () => {
    const m = htmlBlocks('<div>Intro text<p>Para</p>tail <b>end</b></div><p>12:30</p><p translate="no">Brand</p><code>x = y</code>');
    expect(m.blocks.map((b) => b.source)).toEqual(["Intro text", "Para", 'tail <b data-t="0">end</b>']);
  });
});

describe("an engine that moves words out of their tags", () => {
  it("translates the block's texts one by one, so the link keeps its text", async () => {
    const calls: string[][] = [];
    const moving: Translator = {
      batchChars: 10_000,
      batchTexts: 50,
      // As Bergamot did with "Hej <b>Anna</b>, tack": "Hi <b></b>Anna, thanks".
      translate: async (texts) => {
        calls.push(texts);
        return texts.map((t) => (t.includes("data-t") ? t.replace(/<b data-t="(\d+)">([^<]*)<\/b>/g, '<b data-t="$1"></b>$2').toUpperCase() : t.toUpperCase()));
      },
    };
    const out = await translateMessage({ html: '<p>Hej <a href="https://example.com/a">Anna</a>, tack</p><p>Plain words</p>', text: null }, moving, () => {});
    expect(out.html).toContain('<p>HEJ <a href="https://example.com/a">ANNA</a>, TACK</p>');
    expect(out.html).toContain("<p>PLAIN WORDS</p>");
    expect(calls[1]).toEqual(["Hej", "Anna", "tack"]);
  });
});

describe("textBlocks", () => {
  it("unwraps paragraphs, keeps quote marks, blank lines and the signature", async () => {
    const source = "Hi Anna,\n\nthis is a\nwrapped line.\n\n> quoted\n> more\n\n-- \nBob\n12:30";
    const m = textBlocks(source);
    expect(m.blocks.map((b) => b.source)).toEqual(["Hi Anna,", "this is a wrapped line.", "quoted more"]);
    const out = await translateMessage({ html: null, text: source }, fakeTranslator(), () => {});
    expect(out.text).toBe("HI ANNA,\n\nTHIS IS A WRAPPED LINE.\n\n> QUOTED MORE\n\n-- \nBob\n12:30");
  });
});

describe("translateMessage", () => {
  it("translates in batches and shows the first before the rest", async () => {
    const paragraphs = Array.from({ length: 6 }, (_, i) => `<p>paragraph number ${i}</p>`).join("");
    const t = fakeTranslator(40);
    const partials: string[] = [];
    const out = await translateMessage({ html: paragraphs, text: null }, t, (p) => partials.push(p.html ?? ""));
    expect(t.calls.length).toBe(3);
    expect(partials).toHaveLength(1);
    expect(partials[0]).toContain("PARAGRAPH NUMBER 0");
    expect(partials[0]).toContain("paragraph number 5");
    expect(out.html).toContain("PARAGRAPH NUMBER 5");
  });

  it("stops when aborted", async () => {
    const ctrl = new AbortController();
    ctrl.abort();
    await expect(translateMessage({ html: "<p>hello there</p>", text: null }, fakeTranslator(), () => {}, ctrl.signal)).rejects.toThrow();
  });

  it("batches by characters and count, one long block alone", () => {
    const block = (n: number) => ({ source: "x".repeat(n), html: false, apply: () => {} });
    expect(batches([block(5), block(5), block(20), block(1)], 10, 50).map((b) => b.length)).toEqual([2, 1, 1]);
    expect(batches([block(1), block(1), block(1)], 100, 2).map((b) => b.length)).toEqual([2, 1]);
  });
});
