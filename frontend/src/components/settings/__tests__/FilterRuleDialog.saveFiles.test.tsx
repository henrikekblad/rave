import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { FilterRuleDialog } from "../FilterRuleDialog";
import { sourceFromSender } from "@/lib/filterFromSearch";
import { saveFilesOptions } from "@/lib/filterSaveFiles";
import type { CreateFilterRule, FilterRule } from "@/types/filter";

const { createMutate, updateMutate, files } = vi.hoisted(() => ({
  createMutate: vi.fn(),
  updateMutate: vi.fn(),
  files: { enabled: true },
}));

// Webhooks off here: "Notify a webhook" is not offered (FilterRuleDialog.notifyWebhook.test.tsx).
vi.mock("@/hooks/useWebhooks", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useWebhooks")>()),
  useFilterWebhooks: () => ({ available: false, hooks: undefined }),
}));
vi.mock("@/hooks/useFilters", () => ({
  useCreateFilter: () => ({ mutate: createMutate, isPending: false }),
  useUpdateFilter: () => ({ mutate: updateMutate, isPending: false }),
}));
vi.mock("@/hooks/useBulkJobs", () => ({
  useMatchingCount: () => ({ data: { count: 3, capped: false }, isFetching: false }),
  useStartBulkJob: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("@/hooks/useDebouncedValue", () => ({ useDebouncedValue: <T,>(v: T) => v }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn(), warning: vi.fn() } }));
// My files has one folder, Invoices (id 5); nothing inside it.
vi.mock("@/hooks/useFiles", () => ({
  useFilesEnabled: () => files.enabled,
  useFileDetail: (id: number | null) => ({
    data: id === 5 ? { file: { id: 5, name: "Invoices", trashed_at: null }, path: [] } : undefined,
    isError: id === 404,
  }),
  useFileList: (parent: number | null) => ({
    data: { items: parent === null ? [{ id: 5, kind: "folder", name: "Invoices" }] : [], path: parent === 5 ? [{ id: 5, name: "Invoices" }] : [] },
    isLoading: false,
  }),
  useCreateFolder: () => ({ mutate: vi.fn(), isPending: false }),
}));

const TAGS = [{ id: "tag-1", name: "Bills" }];

function openCreate(props: { sieveMode?: boolean } = {}) {
  render(
    <FilterRuleDialog
      mode={{ type: "create", source: sourceFromSender("Shop <billing@shop.example.com>") }}
      folders={["INBOX", "Receipts"]}
      tags={TAGS}
      sieveMode={props.sieveMode ?? false}
      sievePush
      onClose={vi.fn()}
    />,
  );
  return screen.getByRole("dialog", { name: "Create filter" });
}

function actionTypes(dialog: HTMLElement): string[] {
  return within(dialog).getAllByLabelText("Action").map((s) => (s as HTMLSelectElement).value);
}

function saved(): CreateFilterRule {
  return createMutate.mock.calls[0][0] as CreateFilterRule;
}

describe("FilterRuleDialog: Save attachments to Files", () => {
  beforeEach(() => {
    createMutate.mockReset();
    updateMutate.mockReset();
    files.enabled = true;
  });

  it("saves PDFs to Saved from mail by default; the kind and a tag can be chosen", () => {
    const dialog = openCreate();
    fireEvent.change(within(dialog).getAllByLabelText("Action")[0], { target: { value: "save_files" } });
    expect(actionTypes(dialog)).toEqual(["save_files"]);
    expect(within(dialog).getByTestId("save-files-folder").textContent).toBe("Saved from mail");
    expect((within(dialog).getByLabelText("Which attachments") as HTMLSelectElement).value).toBe("pdf");
    expect(within(dialog).getByText(/small pictures such as logos/)).toBeTruthy();
    // Named after what it does.
    expect((within(dialog).getByLabelText("Name") as HTMLInputElement).value).toMatch(/save to Files$/);

    fireEvent.change(within(dialog).getByLabelText("Which attachments"), { target: { value: "pdf_images" } });
    fireEvent.change(within(dialog).getByLabelText("Tag the files"), { target: { value: "tag-1" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save rule" }));

    const action = saved().actions[0];
    expect(action.action_type).toBe("save_files");
    expect(saveFilesOptions(action)).toEqual({ kinds: "pdf_images", tag_id: "tag-1" });
  });

  it("picks a folder of My files, or the top", () => {
    const dialog = openCreate();
    fireEvent.change(within(dialog).getAllByLabelText("Action")[0], { target: { value: "save_files" } });

    fireEvent.click(within(dialog).getByTestId("save-files-folder"));
    let picker = screen.getByTestId("save-files-folder-picker");
    fireEvent.click(within(picker).getByRole("button", { name: /Invoices/ }));
    fireEvent.click(within(picker).getByTestId("folder-picker-confirm"));
    expect(within(dialog).getByTestId("save-files-folder").textContent).toBe("Invoices");

    fireEvent.click(within(dialog).getByTestId("save-files-folder"));
    picker = screen.getByTestId("save-files-folder-picker");
    fireEvent.click(within(picker).getByRole("button", { name: "My files" }));
    fireEvent.click(within(picker).getByTestId("folder-picker-confirm"));
    expect(within(dialog).getByTestId("save-files-folder").textContent).toBe("My files");

    fireEvent.click(within(dialog).getByRole("button", { name: "Save rule" }));
    expect(saveFilesOptions(saved().actions[0])).toEqual({ kinds: "pdf", folder_id: 0 });
  });

  it("is for new mail only: Also apply says so and does not count it", () => {
    const dialog = openCreate();
    fireEvent.change(within(dialog).getAllByLabelText("Action")[0], { target: { value: "save_files" } });
    expect(within(dialog).getByText(/saving to Files are for new mail only/)).toBeTruthy();
    // With a move too, the move applies to the mail already there.
    fireEvent.click(within(dialog).getAllByRole("button", { name: "Add" })[1]);
    expect(within(dialog).getByText(/are not saved to Files; the other actions apply/)).toBeTruthy();
  });

  it("is offered for a server-side Sieve script too, where body conditions stay hidden", () => {
    const dialog = openCreate({ sieveMode: true });
    const action = within(dialog).getAllByLabelText("Action")[0];
    expect(within(action).getByRole("option", { name: "Save attachments to Files" })).toBeTruthy();
    const field = within(dialog).getAllByLabelText("Field")[0];
    expect(within(field).queryByRole("option", { name: "Body (preview)" })).toBeNull();

    fireEvent.change(action, { target: { value: "save_files" } });
    fireEvent.change(within(dialog).getByLabelText("Which attachments"), { target: { value: "all" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save rule" }));
    const action_ = saved().actions[0];
    expect(action_.action_type).toBe("save_files");
    expect(saveFilesOptions(action_)).toEqual({ kinds: "all" });
  });

  it("is not offered without Files", () => {
    files.enabled = false;
    const dialog = openCreate();
    expect(within(within(dialog).getAllByLabelText("Action")[0]).queryByRole("option", { name: "Save attachments to Files" })).toBeNull();
  });

  it("shows a rule's chosen folder, and says when it is gone", () => {
    const rule = (folder: number): FilterRule => ({
      id: "r1", name: "Invoices", enabled: true, priority: 0, match_mode: "all", stop_processing: false,
      conditions: [{ field: "from", op: "contains", value: "billing@" }],
      actions: [{ action_type: "save_files", action_value: JSON.stringify({ folder_id: folder, kinds: "all" }) }],
      created_at: "", updated_at: "",
    });
    render(<FilterRuleDialog mode={{ type: "edit", rule: rule(5) }} folders={[]} tags={TAGS} sieveMode={false} onClose={vi.fn()} />);
    expect(screen.getByTestId("save-files-folder").textContent).toBe("Invoices");
    expect((screen.getByLabelText("Which attachments") as HTMLSelectElement).value).toBe("all");
    cleanup();
    render(<FilterRuleDialog mode={{ type: "edit", rule: rule(404) }} folders={[]} tags={TAGS} sieveMode={false} onClose={vi.fn()} />);
    expect(screen.getByTestId("save-files-folder").textContent).toMatch(/Folder not found/);
  });
});

describe("saveFilesOptions", () => {
  it("reads what the server stores and falls back to the defaults", () => {
    expect(saveFilesOptions({ action_value: null })).toEqual({ kinds: "pdf" });
    expect(saveFilesOptions({ action_value: "not json" })).toEqual({ kinds: "pdf" });
    expect(saveFilesOptions({ action_value: '{"folder_id":7,"tag_id":"t","kinds":"all"}' })).toEqual({ folder_id: 7, tag_id: "t", kinds: "all" });
    expect(saveFilesOptions({ action_value: '{"kinds":"videos"}' })).toEqual({ kinds: "pdf" });
  });
});
