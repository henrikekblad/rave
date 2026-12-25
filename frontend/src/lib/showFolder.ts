import { useUiStore } from "@/stores/useUiStore";

type ListState = Pick<
  ReturnType<typeof useUiStore.getState>,
  "viewMode" | "activeFolder" | "activeTagId" | "activeYear" | "activeSource" | "listFilters" | "searchActive" | "activeTab"
> &
  Partial<Pick<ReturnType<typeof useUiStore.getState>, "listAssigned">>;

/** The IMAP inbox's name is the same in any case; other folders' names are not. */
function sameFolder(a: string, b: string): boolean {
  return a === b || (a.toLowerCase() === "inbox" && b.toLowerCase() === "inbox");
}

/**
 * Whether the mail view shows this folder's whole list already: not a
 * search, a tag, one year, one account, a quick filter or an inbox tab
 * other than Primary (g i from Promotions goes to Primary) of it.
 */
export function isShowingFolder(ui: ListState, folder: string): boolean {
  return (
    ui.viewMode === "mail" &&
    !ui.searchActive &&
    ui.activeTagId === null &&
    ui.activeYear === null &&
    ui.activeSource === null &&
    ui.listFilters.length === 0 &&
    (ui.listAssigned ?? null) === null &&
    (ui.activeTab === null || ui.activeTab === "primary") &&
    sameFolder(ui.activeFolder, folder)
  );
}

/**
 * Show a mail folder, as a click on it in the folder list does (a search
 * ends, the selection goes with the list it was made in). The folder shown
 * already (g i in the Inbox) keeps its selection, as in Gmail: the open
 * message closes and the cursor goes to the first row (issue #156).
 */
export function showFolder(folder: string): void {
  const ui = useUiStore.getState();
  if (isShowingFolder(ui, folder)) {
    ui.backToListTop();
    return;
  }
  ui.setViewMode("mail");
  if (ui.searchActive) ui.clearSearch();
  ui.setActiveFolder(folder);
}
