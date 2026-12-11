import { getSchema, type AnyExtension, type JSONContent } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import HardBreak from "@tiptap/extension-hard-break";
import Link from "@tiptap/extension-link";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { MarkdownManager } from "@tiptap/markdown";
import { Slice, type Node as PMNode, type Schema } from "@tiptap/pm/model";
import type { EditorView } from "@tiptap/pm/view";
import { Marked, type marked } from "marked";

/*
 * A task's notes are Markdown text (iCalendar DESCRIPTION, Google Tasks notes,
 * shared-board card notes). The editor shows them formatted; what it writes
 * back must stay close to what was there, because other apps show the same
 * text: a note opened and left alone is never rewritten (the editor keeps the
 * text it was given until the formatted content really changes), and a note
 * that is edited is written without needless escaping when that reads back the
 * same.
 *
 * Notes can come from other people (shared boards, CalDAV), so HTML in them is
 * shown as the text it is, and links are kept only to http(s) and mailto.
 */

/** Links that notes may hold: web pages and mail addresses. */
export function isSafeHref(href: string | null | undefined): boolean {
  return !!href && /^(https?:\/\/|mailto:)/i.test(href.trim());
}

/** A line break is written as one: plain notes keep their lines (with `breaks`, read back the same). */
const NotesHardBreak = HardBreak.extend({
  renderMarkdown: () => "\n",
});

/**
 * The formatting notes can hold: what Markdown (GFM) has, less images and raw
 * HTML. An editor passes its own checklist item (the tick boxes' behaviour).
 */
export function notesBaseExtensions(taskItem: AnyExtension = TaskItem.configure({ nested: true })): AnyExtension[] {
  return [
    StarterKit.configure({
      heading: { levels: [1, 2, 3] },
      hardBreak: false,
      link: false,
      underline: false,
    }),
    NotesHardBreak,
    Link.configure({
      openOnClick: false,
      autolink: true,
      linkOnPaste: true,
      isAllowedUri: (url) => isSafeHref(url),
      HTMLAttributes: { class: "text-primary underline", target: "_blank", rel: "noopener noreferrer nofollow" },
    }),
    TaskList,
    taskItem,
  ];
}

/** What @tiptap/markdown keeps to itself and is changed here (the version is pinned). */
interface ManagerInternals {
  parseHTMLToken: (token: { text?: string; raw?: string; block?: boolean }) => unknown;
  htmlAsLiteralText: (html: string, isBlock: boolean) => unknown;
  encodeTextForMarkdown: (text: string, node: JSONContent, parentNode?: JSONContent) => string;
}

interface Notes {
  manager: MarkdownManager;
  schema: Schema;
  /** Text written as it is (no escaping or entities), while set. */
  plain: boolean;
}

let notes: Notes | null = null;

function setup(): Notes {
  if (notes) return notes;
  const extensions = notesBaseExtensions();
  // Its own marked: `breaks` (a line break in a note is one) must not change marked for anyone else.
  const md = new Marked({ gfm: true, breaks: true }) as unknown as typeof marked;
  const manager = new MarkdownManager({ marked: md, extensions });
  const state: Notes = { manager, schema: getSchema(extensions), plain: false };
  const inner = manager as unknown as ManagerInternals;
  // HTML in a note is text: never markup, whoever wrote it.
  inner.parseHTMLToken = (token) => inner.htmlAsLiteralText(token.text || token.raw || "", !!token.block);
  const encode = inner.encodeTextForMarkdown.bind(manager);
  inner.encodeTextForMarkdown = (text, node, parentNode) => (state.plain ? text : encode(text, node, parentNode));
  notes = state;
  return state;
}

/** The schema of notes (for tests and for content built outside an editor). */
export function notesSchema(): Schema {
  return setup().schema;
}

function stripUnsafeLinks(node: JSONContent): JSONContent {
  const out: JSONContent = { ...node };
  if (node.marks) {
    const marks = node.marks.filter((m) => m.type !== "link" || isSafeHref(m.attrs?.href));
    if (marks.length) out.marks = marks;
    else delete out.marks;
  }
  if (node.content) out.content = node.content.map(stripUnsafeLinks);
  return out;
}

/** Notes as editor content: Markdown, with HTML as text and only safe links. */
export function parseNotes(text: string): JSONContent {
  const doc = stripUnsafeLinks(setup().manager.parse(text.replace(/\r\n?/g, "\n")));
  if (!doc.content?.length) doc.content = [{ type: "paragraph" }];
  return doc;
}

const isEmptyParagraph = (n: JSONContent) => n.type === "paragraph" && !n.content?.length;

/** The content without the empty paragraphs at its end (the editor keeps one there to type in). */
function trimEnd(doc: JSONContent): JSONContent {
  const content = [...(doc.content ?? [])];
  while (content.length && isEmptyParagraph(content[content.length - 1])) content.pop();
  return { ...doc, content };
}

function sameContent(s: Notes, a: JSONContent, b: JSONContent): boolean {
  try {
    return s.schema.nodeFromJSON(trimEnd(a)).eq(s.schema.nodeFromJSON(trimEnd(b)));
  } catch {
    return false;
  }
}

/**
 * Editor content as Markdown. Text is written as it is when that reads back as
 * the same content (it nearly always does: `a_b`, `2*3`, `&`), and escaped
 * only when it would not.
 */
export function notesToMarkdown(doc: JSONContent): string {
  const s = setup();
  const content = trimEnd(doc);
  if (!content.content?.length) return "";
  s.plain = true;
  let plain: string;
  try {
    plain = s.manager.serialize(content).replace(/\s+$/, "");
  } finally {
    s.plain = false;
  }
  for (const out of [bareLinks(plain), plain]) {
    if (sameContent(s, parseNotes(out), content)) return out;
  }
  return s.manager.serialize(content).replace(/\s+$/, "");
}

/**
 * Links whose text is the address written as the address alone, as a plain
 * note has them (Markdown reads them back as the same links).
 */
function bareLinks(md: string): string {
  return md.replace(/\[([^\]\n]+)\]\(([^()\s]+)\)/g, (all, text: string, href: string) =>
    text === href || href === `mailto:${text}` || href === `http://${text}` ? text : all,
  );
}

/**
 * Keeps notes as they were until their content really changes: `load` takes
 * the text, `next` gives what to store for the editor's current content (the
 * text loaded, while the content is still what it read as).
 */
export class NotesText {
  private original = "";
  private baseline = "";

  load(text: string, doc: JSONContent) {
    this.original = text;
    this.baseline = notesToMarkdown(doc);
  }

  next(doc: JSONContent): string {
    const md = notesToMarkdown(doc);
    return md === this.baseline ? this.original : md;
  }
}

/**
 * Plain text pasted into notes is read as Markdown, line breaks kept (HTML is
 * left to the editor, which keeps what notes can hold of it). Not in code.
 */
export function pasteNotesText(view: EditorView, event: ClipboardEvent): boolean {
  const data = event.clipboardData;
  if (!data || data.types.includes("text/html") || data.files.length > 0) return false;
  const text = data.getData("text/plain");
  if (!text || view.state.selection.$from.parent.type.spec.code) return false;
  const doc = view.state.schema.nodeFromJSON(parseNotes(text));
  view.dispatch(view.state.tr.replaceSelection(Slice.maxOpen(doc.content)).scrollIntoView().setMeta("paste", true).setMeta("uiEvent", "paste"));
  return true;
}

/**
 * Whether `after` differs from `before` only in checklist boxes ticked or
 * unticked (a tick saves the task), and the empty line the editor keeps at the end.
 */
export function isTickOnly(before: PMNode, after: PMNode): boolean {
  let ticked = false;
  const same = (a: PMNode, b: PMNode): boolean => {
    if (a.type !== b.type || a.childCount !== b.childCount) return false;
    if (a.isText) return a.eq(b);
    if (a.type.name === "taskItem") {
      if (a.attrs.checked !== b.attrs.checked) ticked = true;
    } else if (!a.sameMarkup(b)) return false;
    for (let i = 0; i < a.childCount; i++) if (!same(a.child(i), b.child(i))) return false;
    return true;
  };
  const blocks = (doc: PMNode) => {
    const out: PMNode[] = [];
    doc.forEach((n) => out.push(n));
    while (out.length && out[out.length - 1].type.name === "paragraph" && out[out.length - 1].content.size === 0) out.pop();
    return out;
  };
  const a = blocks(before);
  const b = blocks(after);
  return a.length === b.length && a.every((n, i) => same(n, b[i])) && ticked;
}
