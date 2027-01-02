/**
 * A message cut into blocks to translate, and put back together with the
 * translations, keeping its links, lists, tables and formatting.
 *
 * HTML: the message's (already sanitised) HTML is parsed into an inert
 * document (DOMParser: nothing loads or runs). Each block, an element whose
 * content is text and inline elements only (a paragraph, a cell, a list
 * item), is sent to the engine as text with a placeholder tag per inline
 * element (`<b data-t="3">`): the engine moves the tags with the words they
 * wrap. The translation is then rebuilt from text nodes and copies of the
 * message's own elements, matched by their placeholder; no markup the
 * engine returns is used. The result is serialised and shown through the
 * same renderer (sandboxed frame, CSP) as the original.
 *
 * Plain text: paragraphs (lines without a blank between them, with the same
 * quote marks), unwrapped into one line each.
 */

/** Elements that flow inside a line of text. */
const INLINE = new Set([
  "A", "ABBR", "B", "BDI", "BDO", "BIG", "BR", "CITE", "DATA", "DEL", "DFN", "EM", "FONT", "I", "IMG", "INS",
  "KBD", "LABEL", "MARK", "Q", "S", "SAMP", "SMALL", "SPAN", "STRIKE", "STRONG", "SUB", "SUP", "TIME", "TT",
  "U", "VAR", "WBR",
]);

/** Elements without content. */
const VOID = new Set(["BR", "IMG", "WBR"]);

/** Never translated: code, scripts and styles, and what asks not to be. */
const SKIP = new Set(["CODE", "HEAD", "KBD", "MATH", "NOSCRIPT", "PRE", "SAMP", "SCRIPT", "STYLE", "SVG", "TEMPLATE", "TEXTAREA", "TITLE"]);

/** Something worth translating: a letter in it. */
const HAS_LETTER = /\p{L}/u;

/** One block of a message, with what it needs to be put back. */
export interface Block {
  /** What the engine gets. */
  source: string;
  /** Whether `source` is HTML (escaped text with placeholder tags: the engine's HTML mode) or plain text. */
  html: boolean;
  /** Puts the translation in place. */
  apply(translated: string): void;
  /**
   * Whether the translation kept the text of every inline element (a link,
   * bold words). Bergamot sometimes moves a word out of its tag, leaving the
   * tag empty ("Hej <b>Anna</b>" came back as "Hi <b></b>Anna"): the link
   * would lose its text. Then the block's texts are translated one by one
   * (`pieces`, `applyPieces`) instead, which keeps the elements whole at some
   * cost to the translation.
   */
  keepsElements?(translated: string): boolean;
  /** The block's text nodes with letters, each on its own (escaped). */
  pieces?: string[];
  applyPieces?(translated: string[]): void;
}

function skipped(el: Element): boolean {
  return SKIP.has(el.tagName) || el.getAttribute("translate") === "no" || el.classList.contains("notranslate");
}

function isInline(node: Node): boolean {
  return node.nodeType === Node.TEXT_NODE || (node.nodeType === Node.ELEMENT_NODE && INLINE.has((node as Element).tagName) && !skipped(node as Element));
}

/** Whether every descendant of `el` is inline (text and inline elements). */
function allInline(el: Element): boolean {
  for (const child of Array.from(el.childNodes)) {
    if (child.nodeType === Node.COMMENT_NODE) continue;
    if (!isInline(child)) return false;
    if (child.nodeType === Node.ELEMENT_NODE && !allInline(child as Element)) return false;
  }
  return true;
}

function escapeText(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

/**
 * The engine's source for `nodes`: their text, with a placeholder per inline
 * element, which is noted in `elements` by its number.
 */
function skeleton(nodes: Node[], elements: Element[]): string {
  let out = "";
  for (const node of nodes) {
    if (node.nodeType === Node.TEXT_NODE) {
      out += escapeText(node.textContent ?? "");
    } else if (node.nodeType === Node.ELEMENT_NODE) {
      const el = node as Element;
      const n = elements.push(el) - 1;
      if (VOID.has(el.tagName)) {
        out += `<${el.tagName === "BR" ? "br" : "img"} data-t="${n}">`;
      } else {
        out += `<b data-t="${n}">${skeleton(Array.from(el.childNodes), elements)}</b>`;
      }
    }
  }
  return out;
}

/**
 * The translated content for `target`'s document: text nodes, and copies of
 * the original elements its placeholders name (each used once; anything
 * else the engine wrote is left out, its text kept).
 */
function rebuild(from: Node, elements: Element[], used: Set<number>, doc: Document): Node[] {
  const out: Node[] = [];
  for (const node of Array.from(from.childNodes)) {
    if (node.nodeType === Node.TEXT_NODE) {
      out.push(doc.createTextNode(node.textContent ?? ""));
    } else if (node.nodeType === Node.ELEMENT_NODE) {
      const el = node as Element;
      const n = Number(el.getAttribute("data-t"));
      const original = Number.isInteger(n) && el.hasAttribute("data-t") && !used.has(n) ? elements[n] : undefined;
      if (original) {
        used.add(n);
        if (VOID.has(original.tagName)) {
          out.push(original.cloneNode(true));
        } else {
          const copy = original.cloneNode(false) as Element;
          copy.append(...rebuild(el, elements, used, doc));
          out.push(copy);
        }
      } else {
        out.push(...rebuild(el, elements, used, doc));
      }
    }
  }
  return out;
}

/** A block over `nodes` (consecutive children of one parent). */
function blockOf(nodes: Node[], doc: Document): Block | null {
  const text = nodes.map((n) => n.textContent ?? "").join("");
  if (!HAS_LETTER.test(text)) return null;
  const elements: Element[] = [];
  const raw = skeleton(nodes, elements);
  // The spaces around the block stay as they are; the engine gets the words.
  const lead = raw.match(/^\s*/)?.[0] ?? "";
  const trail = raw.slice(lead.length).match(/\s*$/)?.[0] ?? "";
  const source = raw.slice(lead.length, raw.length - trail.length);
  // The text nodes, for translating them one by one (see Block.keepsElements).
  const texts: Text[] = [];
  const walk = (n: Node) => {
    if (n.nodeType === Node.TEXT_NODE) {
      if (HAS_LETTER.test(n.textContent ?? "")) texts.push(n as Text);
    } else n.childNodes.forEach(walk);
  };
  nodes.forEach(walk);
  const parse = (html: string) => new DOMParser().parseFromString(`<body>${html}</body>`, "text/html").body;
  // A text's spaces and leading punctuation (", tack" after a link) stay as
  // they are: alone, the engine drops them.
  const edges = (value: string) => {
    const lead = value.match(/^[\s\p{P}]*/u)?.[0] ?? "";
    const trail = value.slice(lead.length).match(/\s*$/)?.[0] ?? "";
    return { lead, trail, core: value.slice(lead.length, value.length - trail.length) };
  };
  return {
    source,
    html: true,
    keepsElements(translated: string) {
      const out = parse(translated);
      return elements.every((el, n) => {
        if (VOID.has(el.tagName) || !HAS_LETTER.test(el.textContent ?? "")) return true;
        return HAS_LETTER.test(out.querySelector(`[data-t="${n}"]`)?.textContent ?? "");
      });
    },
    pieces: texts.map((t) => escapeText(edges(t.textContent ?? "").core)),
    applyPieces(translated: string[]) {
      texts.forEach((t, i) => {
        const { lead, trail } = edges(t.textContent ?? "");
        const out = translated[i];
        if (out !== undefined) t.textContent = lead + (parse(out).textContent ?? "") + trail;
      });
    },
    apply(translated: string) {
      const parent = nodes[0]?.parentNode;
      if (!parent) return;
      // The source is HTML (text escaped, placeholders): so is the translation.
      const content = rebuild(parse(translated), elements, new Set(), doc);
      if (lead) content.unshift(doc.createTextNode(lead));
      if (trail) content.push(doc.createTextNode(trail));
      const anchor = nodes[nodes.length - 1].nextSibling;
      for (const n of nodes) n.parentNode?.removeChild(n);
      for (const n of content) parent.insertBefore(n, anchor);
    },
  };
}

/** The blocks under `el`, in document order. */
function collect(el: Element, doc: Document, out: Block[]): void {
  if (skipped(el)) return;
  if (allInline(el)) {
    const b = blockOf(Array.from(el.childNodes), doc);
    if (b) out.push(b);
    return;
  }
  // Mixed: runs of inline nodes between the block children are blocks of their own.
  let run: Node[] = [];
  const flush = () => {
    const b = run.length ? blockOf(run, doc) : null;
    if (b) out.push(b);
    run = [];
  };
  for (const child of Array.from(el.childNodes)) {
    if (child.nodeType === Node.COMMENT_NODE) continue;
    if (isInline(child) && (child.nodeType === Node.TEXT_NODE || allInline(child as Element))) {
      run.push(child);
    } else {
      flush();
      if (child.nodeType === Node.ELEMENT_NODE) collect(child as Element, doc, out);
    }
  }
  flush();
}

/** A message's HTML cut into blocks; `html()` serialises it with what was applied so far. */
export interface HtmlMessage {
  blocks: Block[];
  html(): string;
}

export function htmlBlocks(source: string): HtmlMessage {
  const doc = new DOMParser().parseFromString(source, "text/html");
  const blocks: Block[] = [];
  collect(doc.body, doc, blocks);
  return { blocks, html: () => doc.documentElement.outerHTML };
}

/** A plain-text message cut into paragraphs; `text()` joins them with what was applied so far. */
export interface TextMessage {
  blocks: Block[];
  text(): string;
}

export function textBlocks(source: string): TextMessage {
  // Parts: paragraphs (their lines as written, and without their quote
  // marks) and the blank lines between them, in order.
  const parts: { quote: string; raw: string[]; lines: string[]; translated?: string }[] = [];
  let current: (typeof parts)[number] | null = null;
  const lines = source.split(/\r?\n/);
  // The signature (below the "-- " line, RFC 3676: names, addresses,
  // numbers) stays as it is.
  const signature = lines.findIndex((l) => l === "-- " || l === "--");
  for (const [i, line] of lines.entries()) {
    if (signature >= 0 && i >= signature) {
      current = null;
      parts.push({ quote: "", raw: [line], lines: [] });
      continue;
    }
    const m = line.match(/^((?:\s*>)*\s*)(.*)$/) ?? ["", "", line];
    const quote = m[1].replace(/\s+$/, m[1].trim() ? " " : "");
    const body = m[2].trim();
    if (!body) {
      current = null;
      parts.push({ quote, raw: [line], lines: [] });
    } else if (current && current.quote === quote) {
      current.raw.push(line);
      current.lines.push(body);
    } else {
      current = { quote, raw: [line], lines: [body] };
      parts.push(current);
    }
  }
  const blocks: Block[] = [];
  for (const part of parts) {
    const text = part.lines.join(" ");
    if (part.lines.length && HAS_LETTER.test(text)) {
      blocks.push({ source: text, html: false, apply: (t) => (part.translated = t) });
    }
  }
  return {
    blocks,
    text: () => parts.map((p) => (p.translated !== undefined ? p.quote + p.translated : p.raw.join("\n"))).join("\n"),
  };
}
