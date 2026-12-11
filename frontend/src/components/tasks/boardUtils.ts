import type { Board, BoardCard, BoardColumn } from "@/types/task";

/** A card moved: to `column`, right after `after` or before `before` (neither: the bottom). */
export interface CardMove {
  id: string;
  column: string;
  after: string | null;
  before: string | null;
}

/** The cards shown in each column, in board order (archived ones left out). */
export function cardsByColumn(board: Board): Map<string, BoardCard[]> {
  const out = new Map<string, BoardCard[]>(board.columns.map((c) => [c.id, []]));
  for (const card of board.cards) {
    if (!card.archived) out.get(card.column)?.push(card);
  }
  return out;
}

/**
 * Where a card dropped at `index` of a column goes, by its neighbours there
 * (the column as shown, with the card itself left out).
 */
export function spotAt(column: BoardCard[], movedId: string, index: number): { after: string | null; before: string | null } {
  const rest = column.filter((c) => c.id !== movedId);
  const at = Math.max(0, Math.min(index, rest.length));
  return { after: at > 0 ? rest[at - 1].id : null, before: at < rest.length ? rest[at].id : null };
}

/** The board with a move made, as the server will make it (shown before it answers). */
export function moveLocally(board: Board, m: CardMove): Board {
  const card = board.cards.find((c) => c.id === m.id);
  if (!card) return board;
  const rest = board.cards.filter((c) => c.id !== m.id);
  const moved: BoardCard = { ...card, column: m.column, archived: false };
  const col = board.columns.find((c) => c.id === m.column);
  if (col?.role === "done" || col?.role === "cancelled") moved.completed = true;
  else if (col && card.completed) moved.completed = false;
  let at = -1;
  if (m.after) {
    const i = rest.findIndex((c) => c.id === m.after);
    if (i >= 0) at = i + 1;
  }
  if (at < 0 && m.before) at = rest.findIndex((c) => c.id === m.before);
  if (at < 0) {
    // The bottom of the column: after its last card, or where the column starts.
    const order = new Map(board.columns.map((c, i) => [c.id, i]));
    const target = order.get(m.column) ?? 0;
    at = rest.findIndex((c) => (order.get(c.column) ?? 0) > target);
    if (at < 0) at = rest.length;
  }
  return { ...board, cards: [...rest.slice(0, at), moved, ...rest.slice(at)] };
}

/** Markdown checklist items in a card's notes ("- [ ]" / "- [x]", not in code blocks): done and total, or null. */
export function checklist(notes: string): { done: number; total: number } | null {
  let done = 0;
  let total = 0;
  let fence: string | null = null;
  for (const line of notes.split(/\r?\n/)) {
    const f = /^\s{0,3}(`{3,}|~{3,})/.exec(line);
    if (f && (fence === null || (f[1][0] === fence[0] && f[1].length >= fence.length))) {
      fence = fence === null ? f[1] : null;
      continue;
    }
    if (fence !== null) continue;
    const m = /^\s*(?:[-*+]|\d+[.)])\s+\[( |x|X)\](?:\s|$)/.exec(line);
    if (!m) continue;
    total++;
    if (m[1] !== " ") done++;
  }
  return total > 0 ? { done, total } : null;
}

/**
 * The start of a card's notes as plain text, for the card: Markdown marks
 * taken off, checklist items and code blocks left out (the checklist has its
 * own count). Empty when there is nothing else.
 */
export function notesExcerpt(notes: string | null | undefined, max = 240): string {
  if (!notes) return "";
  const out: string[] = [];
  let fence = false;
  for (const raw of notes.split(/\r?\n/)) {
    if (/^\s{0,3}(`{3,}|~{3,})/.test(raw)) {
      fence = !fence;
      continue;
    }
    if (fence || /^\s*(?:[-*+]|\d+[.)])\s+\[( |x|X)\]/.test(raw)) continue;
    const line = raw
      .replace(/^\s{0,3}(?:#{1,6}\s+|>\s?|(?:[-*+]|\d+[.)])\s+)/, "")
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/(\*\*|__|\*|_|~~|`)(?=\S)([^]*?\S)\1/g, "$2")
      .trim();
    if (line) out.push(line);
    if (out.join(" ").length >= max) break;
  }
  const text = out.join(" ");
  return text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text;
}

/** The message key of a role's default column name. */
export const ROLE_KEYS = { todo: "todo", in_progress: "inProgress", done: "done", cancelled: "cancelled" } as const;

/** Columns a card can be moved to by keyboard: the one before or after `column`. */
export function neighbourColumn(columns: BoardColumn[], column: string, step: -1 | 1): BoardColumn | null {
  const i = columns.findIndex((c) => c.id === column);
  if (i < 0) return null;
  return columns[i + step] ?? null;
}
