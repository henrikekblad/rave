import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { FilterRuleDialog } from "../FilterRuleDialog";
import type { AnyMatchingSet, MatchingCount } from "@/hooks/useBulkJobs";
import type { FilterRule } from "@/types/filter";

const { counted, count } = vi.hoisted(() => ({
  counted: [] as (AnyMatchingSet | null)[],
  count: { data: { count: 7, capped: false } as MatchingCount | undefined, fetching: false, error: null as Error | null },
}));

// Webhooks off here: "Notify a webhook" is not offered (FilterRuleDialog.notifyWebhook.test.tsx).
vi.mock("@/hooks/useWebhooks", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useWebhooks")>()),
  useFilterWebhooks: () => ({ available: false, hooks: undefined }),
}));
vi.mock("@/hooks/useFilters", () => ({
  useCreateFilter: () => ({ mutate: vi.fn(), isPending: false }),
  useUpdateFilter: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("@/hooks/useBulkJobs", () => ({
  useMatchingCount: (set: AnyMatchingSet | null, enabled: boolean) => {
    counted.push(enabled ? set : null);
    return { data: enabled ? count.data : undefined, isFetching: enabled && count.fetching, error: enabled ? count.error : null };
  },
  useStartBulkJob: () => ({ mutate: vi.fn(), isPending: false }),
}));
// Count at once (the dialog waits for typing to stop).
vi.mock("@/hooks/useDebouncedValue", () => ({ useDebouncedValue: <T,>(v: T) => v }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn(), warning: vi.fn() } }));
vi.mock("@/hooks/useFiles", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useFiles")>()),
  useFilesEnabled: () => false,
  useFileDetail: () => ({ data: undefined, isError: false }),
}));

const RULE: FilterRule = {
  id: "r1",
  name: "Bills",
  enabled: true,
  priority: 0,
  conditions: [
    { field: "from", op: "domain_equals", value: "example.com" },
    { field: "has_attachment", op: "contains", value: "" },
  ],
  match_mode: "all",
  actions: [
    { action_type: "move", action_value: "Bills" },
    { action_type: "mark_read", action_value: null },
  ],
  stop_processing: false,
  created_at: "",
  updated_at: "",
};

function open(mode: Parameters<typeof FilterRuleDialog>[0]["mode"]) {
  render(<FilterRuleDialog mode={mode} folders={["INBOX", "Bills"]} tags={[]} sieveMode={false} onClose={vi.fn()} />);
  return within(screen.getByTestId("filter-preview"));
}

describe("FilterRuleDialog preview", () => {
  beforeEach(() => {
    counted.length = 0;
    count.data = { count: 7, capped: false };
    count.fetching = false;
    count.error = null;
  });

  it("restates an edited rule in plain words and counts what it matches now, with a link to the search", () => {
    const preview = open({ type: "edit", rule: RULE });
    expect(preview.getByTestId("filter-summary").textContent).toBe(
      "New mail where the sender is at example.com and it has an attachment: move it to Bills and mark it as read.",
    );
    expect(counted.at(-1)).toEqual({ asFilter: true, rule: { conditions: RULE.conditions, match_mode: "all" } });
    expect(preview.getByTestId("filter-count").textContent).toMatch(/^7 messages match now\./);
    const link = preview.getByTestId("filter-preview-search") as HTMLAnchorElement;
    expect(link.getAttribute("href")).toBe(`#/mail/INBOX?q=${encodeURIComponent("in:INBOX from:@example.com has:attachment")}`);
    expect(link.target).toBe("_blank");
    expect(preview.getByText(/Counted in the inbox/)).toBeTruthy();
  });

  it("follows the editor as the rule changes", () => {
    open({ type: "edit", rule: RULE });
    const dialog = screen.getByTestId("filter-rule-dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Any" }));
    expect(within(dialog).getByTestId("filter-summary").textContent).toMatch(/example\.com or it has an attachment/);
    expect(counted.at(-1)).toEqual({ asFilter: true, rule: { conditions: RULE.conditions, match_mode: "any" } });
    // Two conditions, either enough: a search cannot say that.
    expect(within(dialog).queryByTestId("filter-preview-search")).toBeNull();
  });

  it("names the conditions the cache cannot judge instead of a number", () => {
    count.data = { count: 0, capped: false, uncountable: [1] };
    const rule = { ...RULE, conditions: [RULE.conditions[0], { field: "marked_spam" as const, op: "contains" as const, value: "" }] };
    const preview = open({ type: "edit", rule });
    expect(preview.getByTestId("filter-count").textContent).toBe(
      "Can't count: this condition can't be checked on mail already there: Rspamd marked it as spam.",
    );
    expect(preview.queryByTestId("filter-preview-search")).toBeNull();
  });

  it("says “at least” when only the preview of the text is there to look at", () => {
    count.data = { count: 1, capped: false, at_least: true };
    const rule = { ...RULE, conditions: [{ field: "body" as const, op: "contains" as const, value: "invoice" }] };
    const preview = open({ type: "edit", rule });
    expect(preview.getByTestId("filter-count").textContent).toBe("At least 1 message matches now.");
    expect(preview.getByText(/Only the start of each message's text is kept/)).toBeTruthy();
  });

  it("waits for the conditions, shows the count coming, and says when it failed", () => {
    let preview = open({ type: "create" });
    expect(counted.at(-1)).toBeNull();
    expect(preview.getByTestId("filter-count").textContent).toBe("Fill in the conditions to see how many messages match.");
    fireEvent.change(screen.getByLabelText("Value"), { target: { value: "bob@example.com" } });
    expect(preview.getByTestId("filter-count").textContent).toMatch(/^7 messages match now/);
    cleanup();

    count.fetching = true;
    preview = open({ type: "edit", rule: RULE });
    expect(preview.getByTestId("filter-count").textContent).toBe("Counting…");
    cleanup();

    count.fetching = false;
    count.data = undefined;
    count.error = new Error("Server unreachable");
    preview = open({ type: "edit", rule: RULE });
    expect(preview.getByTestId("filter-count").textContent).toMatch(/^Couldn't count the messages that match: /);
  });

  it("is not shown for a rule kept as Sieve text", () => {
    render(
      <FilterRuleDialog mode={{ type: "edit", rule: { ...RULE, conditions: [], actions: [], raw: "if true { keep; }" } }} folders={[]} tags={[]} sieveMode onClose={vi.fn()} />,
    );
    expect(screen.queryByTestId("filter-preview")).toBeNull();
  });
});
