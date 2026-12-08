import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";

const { mockApiPost, demo } = vi.hoisted(() => ({ mockApiPost: vi.fn(), demo: { on: false } }));
vi.mock("@/lib/api", () => ({ apiGet: vi.fn(), apiPost: mockApiPost, apiPatch: vi.fn(), apiDelete: vi.fn() }));
vi.mock("@/lib/ws-context", () => ({ useWsStatus: () => ({ status: "connected", failCount: 0 }) }));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => cap === "demo" && demo.on }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

import { EmptyFolderButton, EmptyFolderDialog } from "../EmptyFolderDialog";

function wrapper() {
  const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } });
  client.setQueryData(["folders"], {
    folders: [{ id: "id-Trash", name: "Trash", delimiter: "/", attributes: [], is_subscribed: true, total_count: 523, unread_count: 0, recent_messages: [] }],
  });
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  }
  return Wrapper;
}

describe("empty trash", () => {
  it("names the folder and its whole count, and stays open and busy until the server is done", async () => {
    let finish: (v: { deleted: number }) => void = () => {};
    mockApiPost.mockReturnValue(new Promise((resolve) => (finish = resolve)));
    const onOpenChange = vi.fn();
    const Wrapper = wrapper();
    render(
      <Wrapper>
        <EmptyFolderDialog folder="Trash" label="Trash" total={523} open onOpenChange={onOpenChange} />
        <EmptyFolderButton folder="Trash" kind="trash" onOpen={() => {}} />
      </Wrapper>,
    );
    expect(screen.getByText("Delete all 523 messages in Trash for good?")).toBeTruthy();

    const confirm = screen.getByRole("button", { name: "Delete for good" });
    fireEvent.click(confirm);
    fireEvent.click(confirm);
    await waitFor(() => expect(mockApiPost).toHaveBeenCalledTimes(1));
    expect(mockApiPost).toHaveBeenCalledWith("/folders/id-Trash/empty", {});
    expect(await screen.findAllByText("Emptying…")).toHaveLength(2);
    for (const b of screen.getAllByRole("button", { name: "Emptying…" })) expect((b as HTMLButtonElement).disabled).toBe(true);
    expect(onOpenChange).not.toHaveBeenCalled();

    await act(async () => finish({ deleted: 523 }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("is locked in the demo, which refuses it", () => {
    demo.on = true;
    const onOpen = vi.fn();
    const Wrapper = wrapper();
    render(
      <Wrapper>
        <EmptyFolderButton folder="Trash" kind="trash" onOpen={onOpen} />
      </Wrapper>,
    );
    const button = screen.getByRole("button", { name: /Empty trash/ });
    expect(button.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(button);
    expect(onOpen).not.toHaveBeenCalled();
    demo.on = false;
  });
});
