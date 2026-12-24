import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { expectNoAxeViolations } from "@/test/dialog";
import type { FilesImportView } from "@/types/files";
import { announceDriveConnectReturn, driveConnectReturn, FilesImportDialog } from "../FilesImport";
import { importPercent } from "@/hooks/useFilesImport";

const toasts = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn(), info: vi.fn() }));
vi.mock("sonner", () => ({ toast: toasts }));

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

function job(p: Partial<FilesImportView> & { id: number }): FilesImportView {
  return {
    kind: "drive",
    state: "running",
    phase: "files",
    google_account_id: 1,
    account_email: "alice@example.com",
    archive_name: null,
    archive_size: null,
    shared: false,
    root_id: 40,
    root_name: "Google Drive (imported 2026-12-14)",
    started_at: 1765000000,
    finished_at: null,
    wait_until: null,
    wait_reason: null,
    error_code: null,
    error: null,
    error_detail: null,
    counts: { files: 10, folders: 2, done: 4, pending: 5, skipped: 1, failed: 0, bytes: 2048, bytes_pending: 0 },
    reasons: { export_too_large: 1 },
    shared_left_out: 0,
    not_imported: [{ name: "Huge doc", state: "skipped", reason: "export_too_large" }],
    source_url: null,
    dry_run: false,
    needs_token: false,
    options: null,
    report: null,
    ...p,
  };
}

interface Server {
  jobs: FilesImportView[];
  driveScope?: boolean;
  extraAccounts?: { id: number; email: string; drive_scope?: boolean }[];
  /** POST /files/import/paperless answers with this error. */
  paperlessError?: { status: number; code: string; message: string; detail?: string };
}

function stub(s: Server) {
  const calls: { method: string; url: string; body?: unknown }[] = [];
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input).replace(/^.*\/api/, "");
    const method = init?.method ?? "GET";
    calls.push({ method, url, body: init?.body ? JSON.parse(String(init.body)) : undefined });
    if (url === "/files/import")
      return json(200, { jobs: s.jobs, google_configured: true, max_archive_bytes: 2 * 1024 * 1024 * 1024, paperless: true, paperless_private_hosts: false });
    if (url === "/files/import/paperless" && s.paperlessError) return json(s.paperlessError.status, { error: s.paperlessError });
    if (url === "/files/import/paperless") return json(201, job({ id: 12, kind: "paperless", dry_run: true, source_url: "https://paperless.example.com" }));
    if (url === "/calendar/google")
      return json(200, { configured: true, accounts: [
          { id: 1, email: "alice@example.com", calendars: [], drive_scope: s.driveScope ?? true },
          ...(s.extraAccounts ?? []).map((a) => ({ calendars: [], ...a })),
        ],
      });
    if (url.startsWith("/calendar/google/connect")) return json(200, { url: "https://accounts.google.com/o/oauth2/v2/auth?x" });
    if (url === "/files/import/drive") return json(200, s.driveScope === false ? { needs_scope: true, job: null } : { needs_scope: false, job: job({ id: 9 }) });
    const m = url.match(/^\/files\/import\/(\d+)\/(stop|resume)$/);
    if (m) return json(200, job({ id: Number(m[1]), state: m[2] === "stop" ? "stopped" : "running" }));
    return json(404, { error: { code: "NOT_FOUND" } });
  });
  vi.stubGlobal("fetch", fetchMock);
  return calls;
}

function renderDialog(onOpenFolder = vi.fn(), connected?: string) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <FilesImportDialog onClose={() => {}} onOpenFolder={onOpenFolder} connected={connected} />
    </QueryClientProvider>,
  );
  return onOpenFolder;
}

describe("Files → Import", () => {
  const location = window.location;
  beforeEach(() => {
    Object.defineProperty(window, "location", { configurable: true, value: { ...location, href: "http://localhost/" } });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    Object.defineProperty(window, "location", { configurable: true, value: location });
  });

  it("shows a running Drive import with its progress, stops it and lists what was not imported", async () => {
    const calls = stub({ jobs: [job({ id: 3 })] });
    const open = renderDialog();
    const card = await screen.findByTestId("files-import-3");
    expect(within(card).getByRole("status").textContent).toContain("4 of 10 files");
    expect(within(card).getByRole("progressbar").getAttribute("aria-valuenow")).toBe("50");
    fireEvent.click(within(card).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls.some((c) => c.method === "POST" && c.url === "/files/import/3/stop")).toBe(true));
    fireEvent.click(within(card).getByRole("button", { name: "What was not imported" }));
    const summary = within(card).getByTestId("files-import-summary");
    expect(summary.textContent).toContain("too large for Google to export (over 10 MB): 1");
    expect(summary.textContent).toContain("Huge doc");
    fireEvent.click(within(card).getByRole("button", { name: "Open Google Drive (imported 2026-12-14)" }));
    expect(open).toHaveBeenCalledWith(40);
    await expectNoAxeViolations(screen.getByTestId("files-import-dialog"));
  });

  it("starts a Drive import with Shared with me and folder names in the user's language", async () => {
    const calls = stub({ jobs: [] });
    renderDialog();
    const controls = await screen.findByTestId("drive-import-1");
    fireEvent.click(within(controls).getByLabelText("Also import Shared with me (into a folder of its own)"));
    fireEvent.click(within(controls).getByRole("button", { name: "Import alice@example.com" }));
    await waitFor(() => expect(calls.find((c) => c.url === "/files/import/drive")).toBeTruthy());
    const body = calls.find((c) => c.url === "/files/import/drive")!.body as Record<string, unknown>;
    expect(body).toMatchObject({ account_id: 1, shared: true, shared_folder: "Shared with me" });
    expect(String(body.folder)).toMatch(/^Google Drive \(imported \d{4}-\d{2}-\d{2}\)$/);
  });

  it("names each Google account when there are several", async () => {
    stub({ jobs: [], driveScope: false, extraAccounts: [{ id: 2, email: "work@example.org", drive_scope: false }] });
    renderDialog();
    expect(within(await screen.findByTestId("drive-import-1")).getByText("alice@example.com")).toBeTruthy();
    expect(within(await screen.findByTestId("drive-import-2")).getByText("work@example.org")).toBeTruthy();
  });

  it("asks Google for Drive access when the grant lacks it", async () => {
    const calls = stub({ jobs: [], driveScope: false });
    renderDialog();
    const controls = await screen.findByTestId("drive-import-1");
    fireEvent.click(within(controls).getByRole("button", { name: "Approve access at Google" }));
    await waitFor(() => expect(calls.some((c) => c.url.startsWith("/calendar/google/connect") && c.url.includes("drive=1") && c.url.includes("hint=alice") && c.url.includes("return=files-import"))).toBe(true));
    await waitFor(() => expect(window.location.href).toContain("accounts.google.com"));
  });

  it("offers Sign in again when Google no longer accepts the sign-in, asking for Drive and the parts that are on (#173)", async () => {
    const calls = stub({ jobs: [job({ id: 7, state: "error", error_code: "FILES_IMPORT_SIGN_IN", error: "Google no longer accepts the sign-in; connect the account again" })] });
    renderDialog();
    const failed = await screen.findByTestId("files-import-7");
    expect(within(failed).getByRole("alert").textContent).toBe("Google no longer accepts Rave's sign-in for this account. Sign in again, then choose Resume.");
    fireEvent.click(within(failed).getByRole("button", { name: "Sign in again" }));
    await waitFor(() => expect(calls.some((c) => c.url === "/calendar/google/connect?hint=alice%40example.com&calendar=1&drive=1&return=files-import")).toBe(true));
    await waitFor(() => expect(window.location.href).toContain("accounts.google.com"));
  });

  it("explains a stopped job's error and offers Resume; a done Takeout import can be removed", async () => {
    const calls = stub({
      jobs: [
        job({ id: 5, state: "error", error_code: "FILES_IMPORT_API_DISABLED", error_detail: "https://console.developers.google.com/apis/api/drive.googleapis.com/overview?project=1" }),
        job({ id: 6, kind: "takeout", account_email: null, archive_name: "takeout-001.zip", state: "done", reasons: { unsafe_path: 1 } }),
      ],
    });
    renderDialog();
    const failed = await screen.findByTestId("files-import-5");
    const link = within(failed).getByRole("link", { name: "enable the Drive API" });
    expect(link.getAttribute("href")).toContain("drive.googleapis.com");
    fireEvent.click(within(failed).getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(calls.some((c) => c.url === "/files/import/5/resume")).toBe(true));
    const done = screen.getByTestId("files-import-6");
    expect(within(done).getByText("Takeout: takeout-001.zip")).toBeTruthy();
    expect(within(done).getByRole("button", { name: "Remove" })).toBeTruthy();
    expect(within(done).queryByRole("button", { name: "Stop" })).toBeNull();
  });

  it("starts a Paperless-ngx dry run with the address, token and choices, and empties the token after an import", async () => {
    const calls = stub({ jobs: [] });
    renderDialog();
    const form = await screen.findByTestId("paperless-form");
    expect(within(form).getByText(/FILES_IMPORT_ALLOWED_PRIVATE_HOSTS/)).toBeTruthy();
    const dry = within(form).getByRole("button", { name: "Dry run" });
    expect((dry as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(within(form).getByLabelText("Server address"), { target: { value: " https://paperless.example.com " } });
    const token = within(form).getByLabelText("API token") as HTMLInputElement;
    expect(token.type).toBe("password");
    fireEvent.change(token, { target: { value: "0123456789abcdef" } });
    fireEvent.click(within(form).getByLabelText("A folder per document type"));
    fireEvent.change(within(form).getByLabelText("File names:"), { target: { value: "date_correspondent_title" } });
    fireEvent.click(dry);
    await waitFor(() => expect(calls.some((c) => c.url === "/files/import/paperless")).toBe(true));
    const body = calls.find((c) => c.url === "/files/import/paperless")?.body as Record<string, unknown>;
    expect(body).toMatchObject({ url: "https://paperless.example.com", token: "0123456789abcdef", folder_id: null, archive_current: true, per_type: true, names: "date_correspondent_title", dry_run: true });
    expect(String(body.folder)).toMatch(/^Paperless-ngx \(imported \d{4}-\d{2}-\d{2}\)$/);
    expect(token.value).toBe("0123456789abcdef");
    fireEvent.click(within(form).getByRole("button", { name: "Import" }));
    await waitFor(() => expect(token.value).toBe(""));
    expect((calls.filter((c) => c.url === "/files/import/paperless").at(-1)?.body as { dry_run: boolean }).dry_run).toBe(false);
  });

  it("says in the user's words why Paperless-ngx could not be imported from", async () => {
    Object.values(toasts).forEach((f) => f.mockClear());
    stub({ jobs: [], paperlessError: { status: 502, code: "FILES_IMPORT_UNREACHABLE", message: "Paperless-ngx could not be reached (timeout)", detail: "timeout" } });
    renderDialog();
    const form = await screen.findByTestId("paperless-form");
    fireEvent.change(within(form).getByLabelText("Server address"), { target: { value: "https://paperless.example.com" } });
    fireEvent.change(within(form).getByLabelText("API token"), { target: { value: "0123456789abcdef" } });
    fireEvent.click(within(form).getByRole("button", { name: "Dry run" }));
    await waitFor(() => expect(toasts.error).toHaveBeenLastCalledWith("Paperless-ngx could not be reached: timeout"));
    cleanup();
    stub({ jobs: [], paperlessError: { status: 400, code: "FILES_IMPORT_URL_REFUSED", message: "This address cannot be used (refused)", detail: "refused" } });
    renderDialog();
    const again = await screen.findByTestId("paperless-form");
    fireEvent.change(within(again).getByLabelText("Server address"), { target: { value: "http://10.0.0.5" } });
    fireEvent.change(within(again).getByLabelText("API token"), { target: { value: "0123456789abcdef" } });
    fireEvent.click(within(again).getByRole("button", { name: "Import" }));
    await waitFor(() => expect(toasts.error).toHaveBeenLastCalledWith(expect.stringMatching(/^This address is not allowed/)));
    cleanup();
    stub({ jobs: [], paperlessError: { status: 429, code: "FILES_IMPORT_TOO_MANY", message: "Too many imports started; wait a few minutes" } });
    renderDialog();
    const third = await screen.findByTestId("paperless-form");
    fireEvent.change(within(third).getByLabelText("Server address"), { target: { value: "https://paperless.example.com" } });
    fireEvent.change(within(third).getByLabelText("API token"), { target: { value: "0123456789abcdef" } });
    fireEvent.click(within(third).getByRole("button", { name: "Dry run" }));
    await waitFor(() => expect(toasts.error).toHaveBeenLastCalledWith("Too many imports started in a short time. Wait a few minutes and try again."));
    Object.values(toasts).forEach((f) => f.mockClear());
  });

  it("says once why a Paperless-ngx server could not be reached", async () => {
    stub({
      jobs: [
        job({ id: 21, kind: "paperless", state: "error", source_url: "https://p.example.com", error_code: "FILES_IMPORT_UNREACHABLE", error: "Paperless-ngx could not be reached (status 502)" }),
        job({ id: 22, kind: "paperless", state: "error", source_url: "https://q.example.com", error_code: "FILES_IMPORT_UNREACHABLE", error: "Paperless-ngx could not be reached (redirect)" }),
      ],
    });
    renderDialog();
    const first = await screen.findByTestId("files-import-21");
    expect(within(first).getByText("Paperless-ngx could not be reached: status 502")).toBeTruthy();
    expect(within(screen.getByTestId("files-import-22")).getByText(/answered with a redirect/)).toBeTruthy();
  });

  it("imports a server again into the earlier import's folder, or a new one when asked", async () => {
    const calls = stub({
      jobs: [job({ id: 30, kind: "paperless", state: "done", source_url: "https://paperless.example.com", root_id: 77, root_name: "Paperless-ngx (imported 2026-12-01)" })],
    });
    renderDialog();
    const form = await screen.findByTestId("paperless-form");
    fireEvent.change(within(form).getByLabelText("API token"), { target: { value: "0123456789abcdef" } });
    expect(within(form).getByTestId("paperless-target").textContent).toBe("the folder of the earlier import, Paperless-ngx (imported 2026-12-01)");
    fireEvent.click(within(form).getByRole("button", { name: "Import" }));
    await waitFor(() => expect(calls.some((c) => c.url === "/files/import/paperless")).toBe(true));
    expect((calls.filter((c) => c.url === "/files/import/paperless").at(-1)?.body as { new_folder?: boolean }).new_folder).toBeUndefined();
    fireEvent.change(within(form).getByLabelText("API token"), { target: { value: "0123456789abcdef" } });
    fireEvent.click(within(form).getByRole("button", { name: "Use a new folder" }));
    expect(within(form).getByTestId("paperless-target").textContent).toMatch(/^a new folder, Paperless-ngx \(imported /);
    fireEvent.click(within(form).getByRole("button", { name: "Import" }));
    await waitFor(() => expect(calls.filter((c) => c.url === "/files/import/paperless").length).toBe(2));
    expect((calls.filter((c) => c.url === "/files/import/paperless").at(-1)?.body as { new_folder?: boolean }).new_folder).toBe(true);
  });

  it("shows a dry run's findings and asks for the token again to go on", async () => {
    const report = {
      documents: 3, listed: 3, already_imported: 1, with_archive: 2, bytes: 4096, notes: 2,
      tags: { total: 2, new: ["Bills"] }, correspondents: { total: 1, new: [] }, types: { total: 1, new: ["Invoice"] }, fields: { total: 2, new: ["Amount"] },
      fields_left_out: [{ name: "Related", reason: "documentlink", detail: "" }],
      asn_conflicts: [{ asn: 7, title: "Power bill", other: "binder.pdf" }],
      values_skipped: [], archive_skipped: [],
      rules: [{ name: "Paperless tag: Bills", created: false, reason: null }, { name: "Paperless tag: Guess", created: false, reason: "auto" }, { name: "Paperless tag: Old", created: false, reason: "deleted" }],
      saved_views: [{ name: "Power bills", created: false, query: "tag:Bills", reason: null, detail: "" }, { name: "Inbox", created: false, query: null, reason: "unsupported_filter", detail: "rule 7" }, { name: "Bills", created: false, query: "tag:Bills", reason: "name_exists", detail: "" }],
      storage_paths: ["By year"], not_readable: [], nested_tags: ["Home/Insurance"], matched_existing: 0,
      also_elsewhere: 0, elsewhere: [], renamed: 0, names: "title" as const, name_examples: ["Broadband.pdf", "Broadband 2026-02-10.pdf"], name_collisions: 1,
    };
    const elsewhere = [
      { title: "Broadband", file_id: 501, other_id: 41, other_name: "scan_0001.pdf", other_folder_id: 40, other_folder: "Google Drive (imported 2026-11-01)/Bills" },
      { title: "Insurance", file_id: 502, other_id: 42, other_name: "insurance.pdf", other_folder_id: null, other_folder: "" },
    ];
    stub({
      jobs: [
        job({ id: 12, kind: "paperless", state: "done", dry_run: true, source_url: "https://paperless.example.com", root_name: null, report }),
        job({ id: 13, kind: "paperless", state: "stopped", source_url: "https://paperless.example.com", needs_token: true, report: { ...report, documents: 3, listed: 3, matched_existing: 2, also_elsewhere: 2, elsewhere, renamed: 3 } }),
      ],
    });
    const onOpenFolder = renderDialog();
    const dry = await screen.findByTestId("files-import-12");
    expect(within(dry).getByText("Dry run done: nothing was written")).toBeTruthy();
    expect(within(dry).getByText(/3 documents \(1 imported before\)/)).toBeTruthy();
    expect(within(dry).getByText("Related — document links are not supported")).toBeTruthy();
    expect(within(dry).getByText("ASN 7: Power bill (kept by binder.pdf)")).toBeTruthy();
    expect(within(dry).getByText("Paperless tag: Guess — automatic (learned) matching has no counterpart")).toBeTruthy();
    expect(within(dry).getByText("Paperless tag: Old — made by an earlier import and deleted here since")).toBeTruthy();
    expect(within(dry).getByText("Power bills: tag:Bills")).toBeTruthy();
    expect(within(dry).getByText("Bills — a saved view with this name is here already")).toBeTruthy();
    expect(within(dry).getByText("By year")).toBeTruthy();
    expect(within(dry).getByText("Tags with “/” in their name, nested here (A/B is below A)")).toBeTruthy();
    expect(within(dry).getByText("Home/Insurance")).toBeTruthy();
    expect(
      within(dry).getByText(
        "Names: Title (the date added when the name is taken). 1 document shares its name with another and gets the date (then a number). For example: Broadband.pdf, Broadband 2026-02-10.pdf",
      ),
    ).toBeTruthy();
    expect(within(dry).getByText(/^Whether a document's content is already in Files is seen only while importing/)).toBeTruthy();
    expect(within(dry).queryByTestId("paperless-elsewhere")).toBeNull();
    const stopped = screen.getByTestId("files-import-13");
    expect(within(stopped).getByText("2 documents were already files here: what those files lacked was filled in from Paperless-ngx")).toBeTruthy();
    const also = within(stopped).getByTestId("paperless-elsewhere");
    expect(within(also).getByText("2 documents also existed elsewhere in Files; they were added here too (no extra space)")).toBeTruthy();
    expect(also.textContent).toContain("Broadband: the same content as scan_0001.pdf in Google Drive (imported 2026-11-01)/Bills");
    expect(also.textContent).toContain("Insurance: the same content as insurance.pdf in My files");
    fireEvent.click(within(also).getByRole("button", { name: "Google Drive (imported 2026-11-01)/Bills" }));
    expect(onOpenFolder).toHaveBeenCalledWith(40);
    expect(within(also).queryByRole("button", { name: "My files" })).toBeNull();
    expect(within(stopped).getByText("3 files brought by earlier runs were renamed to the chosen file names")).toBeTruthy();
    expect(within(stopped).queryByText(/Names: /)).toBeNull();
    expect(within(stopped).queryByRole("button", { name: "Resume" })).toBeNull();
    expect(within(stopped).getByText("Enter the API token and choose Import to go on where it stopped.")).toBeTruthy();
    expect((screen.getByLabelText("Server address") as HTMLInputElement).value).toBe("https://paperless.example.com");
  });

  it("explains in the public demo that importing is off, and asks the server nothing", async () => {
    const calls = stub({ jobs: [] });
    const fetchMock = vi.mocked(fetch);
    fetchMock.mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input).replace(/^.*\/api/, "");
      calls.push({ method: init?.method ?? "GET", url });
      if (url === "/health") return json(200, { status: "ok", capabilities: ["files", "demo"] });
      if (url === "/files/import") return json(200, { jobs: [], google_configured: false, max_archive_bytes: 1024 });
      return json(403, { error: { code: "DEMO_MODE" } });
    });
    // The app has the server's capabilities long before Files → Import opens.
    const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
    client.setQueryData(["health"], { status: "ok", capabilities: ["files", "demo"] });
    render(
      <QueryClientProvider client={client}>
        <FilesImportDialog onClose={() => {}} />
      </QueryClientProvider>,
    );
    const note = await screen.findByTestId("files-import-demo");
    expect(note.textContent).toContain("Importing is turned off in the demo");
    const locked = screen.getByTestId("takeout-locked");
    expect(locked.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(locked);
    expect(screen.queryByTestId("takeout-input")).toBeNull();
    expect(calls.some((c) => c.url === "/calendar/google")).toBe(false);
    expect(calls.filter((c) => c.method !== "GET")).toEqual([]);
    expect(toasts.error).not.toHaveBeenCalled();
  });

  it("counts progress by files once the listing is done", () => {
    expect(importPercent(job({ id: 1, phase: "list" }))).toBe(0);
    expect(importPercent(job({ id: 1 }))).toBe(50);
    expect(importPercent(job({ id: 1, state: "done" }))).toBe(100);
  });
});

describe("back from Google's consent for Drive", () => {
  beforeEach(() => Object.values(toasts).forEach((f) => f.mockClear()));
  afterEach(() => {
    vi.unstubAllGlobals();
    window.history.replaceState(null, "", "/");
  });
  /** Read and announce, as the Files view does. */
  const takeDriveConnectReturn = () => {
    const r = driveConnectReturn();
    if (r) announceDriveConnectReturn(r);
    return r?.email ?? null;
  };

  it("names the account and says Google Drive is connected, then drops the note from the URL", () => {
    window.history.replaceState(null, "", "/mail?google=connected&account=alice%40example.com&connected=drive&google_for=files-import#/files");
    expect(takeDriveConnectReturn()).toBe("alice@example.com");
    expect(toasts.success).toHaveBeenCalledWith("Google Drive connected for alice@example.com. You can import it now.");
    expect(toasts.success.mock.calls[0][0]).not.toMatch(/calendar/i);
    expect(window.location.search).toBe("");
    expect(window.location.hash).toBe("#/files");
    // Once only.
    expect(takeDriveConnectReturn()).toBeNull();
  });

  it("says so when Google did not grant Drive, and when it was cancelled or failed", () => {
    window.history.replaceState(null, "", "/mail?google=no_drive&account=alice%40example.com&connected=&google_for=files-import#/files");
    expect(takeDriveConnectReturn()).toBe("alice@example.com");
    expect(toasts.error).toHaveBeenLastCalledWith(expect.stringMatching(/didn't grant access to Drive.*tick/));
    window.history.replaceState(null, "", "/mail?google=cancelled&google_for=files-import#/files");
    expect(takeDriveConnectReturn()).toBe("");
    expect(toasts.error).toHaveBeenLastCalledWith("Connecting Google Drive was cancelled.");
    window.history.replaceState(null, "", "/mail?google=whatever&google_for=files-import#/files");
    takeDriveConnectReturn();
    expect(toasts.error).toHaveBeenLastCalledWith("Google did not accept the sign-in; try again.");
    expect(toasts.success).not.toHaveBeenCalled();
  });

  it("leaves Settings' own returns alone", () => {
    window.history.replaceState(null, "", "/mail?google=connected#/settings/accounts");
    expect(takeDriveConnectReturn()).toBeNull();
    expect(window.location.search).toBe("?google=connected");
    expect(toasts.success).not.toHaveBeenCalled();
  });

  it("marks the account just connected, ready to import", async () => {
    stub({ jobs: [], extraAccounts: [{ id: 2, email: "work@example.org", drive_scope: false }] });
    renderDialog(vi.fn(), "Alice@example.com");
    const controls = await screen.findByTestId("drive-import-1");
    expect(controls.getAttribute("data-highlight")).toBe("true");
    expect((within(controls).getByRole("button", { name: "Import alice@example.com" }) as HTMLButtonElement).disabled).toBe(false);
    expect(screen.getByTestId("drive-import-2").getAttribute("data-highlight")).toBeNull();
  });
});
