"use client";

import { useEffect } from "react";
import { useUiStore } from "@/stores/useUiStore";
import { isPhoneLayout } from "@/lib/layout";

/** A row of a list: a message in its folder. */
interface Row {
  folder_name: string;
  uid: number;
}

/**
 * The list on screen puts its keyboard cursor on its first row when it is
 * entered (useUiStore.listCursorToFirst: page load, another folder or tag, a
 * g-jump), as Gmail does, so x, o, e and the other keys act at once. Waits for
 * the list's own rows (`ready`: not the previous list's, still shown while the
 * new one loads); then the request is spent, whatever it found.
 *
 * Nothing changes while a message is open (the folder's newest one opened by
 * itself, or one the user opened: j/k step through messages), while a
 * selection is made (but for the one g i keeps in the folder shown already), without keyboard shortcuts, on a phone (no keyboard
 * cursor there) or outside the mail. A cursor already on a row of this list
 * stays (`onScreen`); one left on a row the list does not show (the folder's,
 * under a search) moves to the first row. `opening` says that the list is
 * about to open its newest message (after it has painted): as with a message
 * open, the cursor stays off. The focus and the scroll position
 * are left alone: the first row is at the top of a list just entered.
 */
export function useFirstRowCursor(
  first: Row | null | undefined,
  ready: boolean,
  onScreen: (uid: number) => boolean,
  opening?: () => boolean,
): void {
  const pending = useUiStore((s) => s.listCursorToFirst);
  const firstFolder = first?.folder_name;
  const firstUid = first?.uid;
  useEffect(() => {
    if (!pending || !ready) return;
    const ui = useUiStore.getState();
    ui.setListCursorToFirst(false);
    if (firstFolder === undefined || firstUid === undefined) return;
    if (ui.viewMode !== "mail" || ui.shortcutPreset === "off" || isPhoneLayout()) return;
    if (ui.selectedMessageUid !== null || opening?.()) return;
    // A selection kept by g i in the folder shown (backToListTop) does not hold it back.
    if (pending !== "withSelection" && (ui.selectedMessageUids.length > 0 || ui.bulkSelectMode)) return;
    if (ui.listCursorUid !== null && onScreen(ui.listCursorUid)) return;
    ui.setListCursor(firstUid, firstFolder === ui.activeFolder ? undefined : firstFolder);
    // onScreen and opening are read when the request is taken, not reasons to run again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pending, ready, firstFolder, firstUid]);
}
