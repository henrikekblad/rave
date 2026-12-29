import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { FilterRuleDialog } from "../FilterRuleDialog";
import { sourceFromSender } from "@/lib/filterFromSearch";
import type { Webhook } from "@/hooks/useWebhooks";
import type { CreateFilterRule, FilterRule } from "@/types/filter";

const { createMutate, updateMutate, hooks } = vi.hoisted(() => ({
  createMutate: vi.fn(),
  updateMutate: vi.fn(),
  hooks: { available: true, list: [] as Webhook[] | undefined },
}));

vi.mock("@/hooks/useWebhooks", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useWebhooks")>()),
  useFilterWebhooks: () => ({ available: hooks.available, hooks: hooks.list }),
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
vi.mock("@/hooks/useFiles", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useFiles")>()),
  useFilesEnabled: () => false,
  useFileDetail: () => ({ data: undefined, isError: false }),
}));

function webhook(over: Partial<Webhook> = {}): Webhook {
  return {
    id: "wh_home",
    name: "Home Assistant",
    target: "http://homeassistant.example.com:8123",
    events: ["message.filtered"],
    scopes: ["mail.read"],
    options: { chat_filter: "notify", chat_accounts: ["main"] },
    token_id: null,
    enabled: true,
    disabled_reason: null,
    fail_streak: 0,
    last_success_at: null,
    last_attempt_at: null,
    last_error: null,
    previous_secret_until: null,
    queued: 0,
    created_at: 0,
    updated_at: 0,
    ...over,
  };
}

function openCreate() {
  render(
    <FilterRuleDialog
      mode={{ type: "create", source: sourceFromSender("Alarm <alarm@example.com>") }}
      folders={["INBOX", "Alerts"]}
      tags={[]}
      sieveMode={false}
      onClose={vi.fn()}
    />,
  );
  return screen.getByRole("dialog", { name: "Create filter" });
}

function saved(): CreateFilterRule {
  return createMutate.mock.calls[0][0] as CreateFilterRule;
}

describe("FilterRuleDialog: Notify a webhook", () => {
  beforeEach(() => {
    cleanup();
    createMutate.mockReset();
    updateMutate.mockReset();
    hooks.available = true;
    hooks.list = [webhook(), webhook({ id: "wh_off", name: "Old receiver", enabled: false })];
  });

  it("picks one of the webhooks that take filter mail, says what is sent, and saves its id", () => {
    const dialog = openCreate();
    fireEvent.change(within(dialog).getAllByLabelText("Action")[0], { target: { value: "notify_webhook" } });
    const select = within(dialog).getByTestId("notify-webhook-select") as HTMLSelectElement;
    expect(Array.from(select.options).map((o) => o.textContent)).toEqual(["Webhook", "Home Assistant", "Old receiver (off)"]);
    expect(within(dialog).getByText(/sender, subject and date of matching new mail/)).toBeTruthy();

    // None chosen yet: not saved.
    fireEvent.click(within(dialog).getByRole("button", { name: "Save rule" }));
    expect(createMutate).not.toHaveBeenCalled();

    fireEvent.change(select, { target: { value: "wh_home" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save rule" }));
    expect(saved().actions).toEqual([{ action_type: "notify_webhook", action_value: "wh_home" }]);
  });

  it("chooses the only webhook there is, and is for new mail only", () => {
    hooks.list = [webhook()];
    const dialog = openCreate();
    fireEvent.change(within(dialog).getAllByLabelText("Action")[0], { target: { value: "notify_webhook" } });
    expect((within(dialog).getByTestId("notify-webhook-select") as HTMLSelectElement).value).toBe("wh_home");
    expect(within(dialog).getByText(/notifying a webhook are for new mail only/)).toBeTruthy();
  });

  it("links to the webhooks when none takes filter mail", () => {
    hooks.list = [];
    const dialog = openCreate();
    fireEvent.change(within(dialog).getAllByLabelText("Action")[0], { target: { value: "notify_webhook" } });
    expect(within(dialog).queryByTestId("notify-webhook-select")).toBeNull();
    const none = within(dialog).getByTestId("notify-webhook-none");
    expect(none.textContent).toMatch(/No webhook takes mail from filter rules/);
    expect(within(none).getByRole("link").getAttribute("href")).toBe("#/settings/webhooks");
  });

  it("is not offered with webhooks off, but a saved one still shows", () => {
    hooks.available = false;
    hooks.list = undefined;
    const dialog = openCreate();
    const types = Array.from((within(dialog).getAllByLabelText("Action")[0] as HTMLSelectElement).options).map((o) => o.value);
    expect(types).not.toContain("notify_webhook");
    cleanup();

    hooks.list = [];
    const rule: FilterRule = {
      id: "r1",
      name: "Alarm",
      enabled: true,
      priority: 0,
      conditions: [{ field: "from", op: "contains", value: "alarm@example.com" }],
      match_mode: "all",
      actions: [{ action_type: "notify_webhook", action_value: "wh_gone" }],
      stop_processing: false,
      created_at: "",
      updated_at: "",
      agent: false,
    };
    render(<FilterRuleDialog mode={{ type: "edit", rule }} folders={["INBOX"]} tags={[]} sieveMode={false} onClose={vi.fn()} />);
    const edit = screen.getByRole("dialog");
    expect((within(edit).getAllByLabelText("Action")[0] as HTMLSelectElement).value).toBe("notify_webhook");
    const select = within(edit).getByTestId("notify-webhook-select") as HTMLSelectElement;
    expect(select.options[select.selectedIndex].textContent).toBe("Webhook not found");
  });
});
