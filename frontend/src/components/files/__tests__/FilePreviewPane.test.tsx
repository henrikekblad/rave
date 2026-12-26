import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAuthStore } from "@/stores/useAuthStore";
import { useUiStore } from "@/stores/useUiStore";
import { TAGS, entry, requests, stubFilesServer } from "@/test/filesServer";
import { fakeViewport, resetViewport } from "@/test/viewport";
import { FilesPanel } from "../FilesPanel";

const toasts = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn(), info: vi.fn() }));
vi.mock("sonner", () => ({ toast: toasts }));

const [RECEIPTS] = TAGS;
const pdf = (id: number, name: string, tags = [RECEIPTS]) => entry({ id, name, file_type: "pdf", mime: "application/pdf", tags });
const ITEMS = [entry({ id: 1, name: "Archive", kind: "folder" }), pdf(2, "a-invoice.pdf"), pdf(3, "b-receipt.pdf"), pdf(4, "c-letter.pdf")];

function renderPanel() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <FilesPanel />
    </QueryClientProvider>,
  );
}

const names = () => screen.getAllByTestId("file-name").map((b) => b.textContent);
const toggle = () => screen.queryByRole("button", { name: "Preview pane" });
const pane = () => screen.getByRole("region", { name: "Preview" });
const paneNote = () => within(pane()).getByTestId("files-preview-pane-empty").textContent;
/** The file the pane shows (its header). */
const shown = () => within(pane()).queryByRole("heading", { level: 2 })?.textContent?.replace(/\s*\(.*\)$/, "") ?? null;
const detailsHeading = () => within(screen.getByTestId("file-details")).getByRole("heading", { level: 2 }).textContent;
const row = (name: string) => screen.getAllByTestId("file-row").find((r) => r.textContent?.includes(name))!;
const contentFetches = (fetchMock: ReturnType<typeof vi.fn>) => requests(fetchMock, "GET", /^\/files\/\d+\/content/);
const saved = () => JSON.parse(localStorage.getItem("rav-ui-settings") ?? "{}");

describe("the preview pane of Files", () => {
  beforeEach(() => {
    fakeViewport(1440, 900);
    localStorage.removeItem("rav-ui-settings");
    useAuthStore.setState({ accounts: [{ id: "a1", email: "alex@example.com", imapHost: "imap", smtpHost: "smtp" }], activeAccountId: "a1" });
    act(() =>
      useUiStore.setState({ viewMode: "files", filesPlace: null, filesShowDetails: false, filesPreviewPane: false, filesPaneListWidth: 360, shortcutPreset: "gmail" }),
    );
    Object.values(toasts).forEach((f) => f.mockClear());
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    resetViewport();
  });

  it("is off by default; the toolbar toggle turns it on with the details, kept on this device", async () => {
    stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    expect(toggle()?.getAttribute("aria-pressed")).toBe("false");
    expect(screen.queryByTestId("files-preview-pane")).toBeNull();
    fireEvent.click(toggle()!);
    expect(toggle()?.getAttribute("aria-pressed")).toBe("true");
    expect(pane()).toBeTruthy();
    expect(screen.getByRole("button", { name: "Details" }).getAttribute("aria-pressed")).toBe("true");
    expect(saved()).toMatchObject({ filesPreviewPane: true, filesShowDetails: true });
    fireEvent.click(toggle()!);
    expect(screen.queryByTestId("files-preview-pane")).toBeNull();
    expect(saved().filesPreviewPane).toBe(false);
  });

  it("the list's width beside it is kept on this device", () => {
    act(() => useUiStore.getState().setFilesPaneListWidth(420));
    expect(saved().filesPaneListWidth).toBe(420);
    expect(useUiStore.getState().filesPaneListWidth).toBe(420);
  });

  it("is not offered on phones or in a window too narrow for four columns, even when on", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true }));
    for (const [w, h] of [
      [390, 844],
      [900, 700],
      [1100, 800],
    ]) {
      fakeViewport(w, h);
      stubFilesServer({ items: ITEMS });
      const view = renderPanel();
      await waitFor(() => expect(names()).toHaveLength(4));
      expect(toggle()).toBeNull();
      expect(screen.queryByTestId("files-preview-pane")).toBeNull();
      view.unmount();
    }
  });

  it("says what to do with nothing, a folder or several items selected, and fetches nothing", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true }));
    const { fetchMock } = stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    expect(paneNote()).toBe("Select a file to see it here.");
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Archive" }));
    expect(paneNote()).toBe("Folders have no preview. Open the folder to see its files.");
    fireEvent.click(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" }));
    expect(paneNote()).toBe("2 selected. Select one file to see it here.");
    await act(() => new Promise((r) => setTimeout(r, 250)));
    expect(contentFetches(fetchMock)).toHaveLength(0);
    // One file: now it is fetched.
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Archive" }));
    await waitFor(() => expect(contentFetches(fetchMock).length).toBeGreaterThan(0));
    expect(contentFetches(fetchMock).every((c) => c.url.startsWith("/files/2/"))).toBe(true);
  });

  it("with the details on, says nothing for a folder (the details show it); nothing selected at the top still says what to do", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true, filesShowDetails: true }));
    stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    // The top of My files: no folder in the details, so the pane says what to do.
    expect(paneNote()).toBe("Select a file to see it here.");
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Archive" }));
    await waitFor(() => expect(detailsHeading()).toBe("Archive"));
    expect(within(pane()).queryByTestId("files-preview-pane-empty")).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" }));
    expect(paneNote()).toBe("2 selected. Select one file to see it here.");
  });

  it("keeps its narrowest width: the list and the details give way, its header is clipped to it and is its only title", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true, filesShowDetails: true, filesPaneListWidth: 500, filesDetailWidth: 600 }));
    stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    const section = screen.getByTestId("files-preview-pane");
    expect(section.style.minWidth).toBe("288px");
    expect(section.className).toContain("overflow-hidden");
    const list = screen.getByRole("region", { name: "My files" });
    expect(list.className.split(" ")).toContain("shrink");
    expect(list.style.minWidth).toBe("320px");
    fireEvent.click(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" }));
    await waitFor(() => expect(shown()).toBe("a-invoice.pdf"));
    const details = screen.getByTestId("files-details-pane");
    expect(details.className.split(" ")).toEqual(expect.arrayContaining(["shrink", "bg-background"]));
    expect(details.style.minWidth).toBe("260px");
    expect(within(section).getAllByRole("heading")).toHaveLength(1);
  });

  it("shows the selected file; arrow keys and j/k move the selection, the preview and the details follow", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true, filesShowDetails: true }));
    stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" }));
    await waitFor(() => expect(shown()).toBe("a-invoice.pdf"));
    await waitFor(() => expect(detailsHeading()).toBe("a-invoice.pdf"));
    expect(within(pane()).getByRole("group", { name: "Preview of a-invoice.pdf" })).toBeTruthy();

    const first = row("a-invoice.pdf");
    first.focus();
    fireEvent.keyDown(first, { key: "ArrowDown" });
    await waitFor(() => expect(shown()).toBe("b-receipt.pdf"));
    expect(detailsHeading()).toBe("b-receipt.pdf");
    expect(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" })).toHaveProperty("checked", false);
    expect(document.activeElement).toBe(row("b-receipt.pdf"));

    fireEvent.keyDown(document.body, { key: "j" });
    await waitFor(() => expect(shown()).toBe("c-letter.pdf"));
    expect(detailsHeading()).toBe("c-letter.pdf");
    fireEvent.keyDown(row("c-letter.pdf"), { key: "ArrowUp" });
    await waitFor(() => expect(shown()).toBe("b-receipt.pdf"));
  });

  it("j and k work with the details hidden, and not while typing", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true, filesShowDetails: false }));
    stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" }));
    await waitFor(() => expect(shown()).toBe("a-invoice.pdf"));
    fireEvent.keyDown(document.body, { key: "j" });
    await waitFor(() => expect(shown()).toBe("b-receipt.pdf"));
    const search = screen.getByRole("searchbox", { name: "Search files" });
    fireEvent.keyDown(search, { key: "j" });
    await act(() => new Promise((r) => setTimeout(r, 250)));
    expect(shown()).toBe("b-receipt.pdf");
  });

  it("keys pressed in the pane are not the list's: Delete does not trash the file", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true }));
    const { fetchMock } = stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" }));
    await waitFor(() => expect(shown()).toBe("a-invoice.pdf"));
    // The header's link (a PDF jsdom cannot read adds a Download fallback below it).
    fireEvent.keyDown(within(pane()).getAllByRole("link", { name: "Download" })[0], { key: "Delete" });
    await act(() => new Promise((r) => setTimeout(r, 20)));
    expect(requests(fetchMock, "DELETE", "/files/2")).toHaveLength(0);
  });

  it("Done on a file to review goes to the next one, and the preview follows", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true, filesShowDetails: true, filesPlace: "search:tag:Receipts" }));
    stubFilesServer({ items: ITEMS, displayPrefs: { files_review_tag: "t1" } });
    renderPanel();
    await waitFor(() => expect(names()).toEqual(["a-invoice.pdf", "b-receipt.pdf", "c-letter.pdf"]));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select a-invoice.pdf" }));
    await waitFor(() => expect(shown()).toBe("a-invoice.pdf"));
    fireEvent.click(await screen.findByRole("button", { name: "Done" }));
    await waitFor(() => expect(shown()).toBe("b-receipt.pdf"));
    expect(detailsHeading()).toBe("b-receipt.pdf");
  });

  it("a file's name selects it first, then opens the full preview", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true }));
    stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    const name = () => screen.getAllByTestId("file-name").find((b) => b.textContent === "c-letter.pdf")!;
    fireEvent.click(name());
    await waitFor(() => expect(shown()).toBe("c-letter.pdf"));
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.click(name());
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("opens the full preview from the pane, which is emptied meanwhile", async () => {
    act(() => useUiStore.setState({ filesPreviewPane: true }));
    stubFilesServer({ items: ITEMS });
    renderPanel();
    await waitFor(() => expect(names()).toHaveLength(4));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select b-receipt.pdf" }));
    await waitFor(() => expect(shown()).toBe("b-receipt.pdf"));
    fireEvent.click(within(pane()).getByRole("button", { name: "Open full preview" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("b-receipt.pdf")).toBeTruthy();
    expect(within(screen.getByTestId("files-preview-pane")).queryByTestId("attachment-preview-embedded")).toBeNull();
    fireEvent.keyDown(dialog, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() => expect(shown()).toBe("b-receipt.pdf"));
  });
});
