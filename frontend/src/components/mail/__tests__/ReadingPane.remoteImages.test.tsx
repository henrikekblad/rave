import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";

// The reader's remote image banner: "Show images" in every mode, and
// "Always show images from this sender" where the allow list counts.

vi.mock("@/hooks/useMute", async () => (await import("@/test/muteFollowUpMocks")).muteModule);
vi.mock("@/hooks/useFollowUps", async () => (await import("@/test/muteFollowUpMocks")).followUpModule);
vi.mock("framer-motion", () => ({
  AnimatePresence: ({ children }: { children: ReactNode }) => <>{children}</>,
  motion: { div: ({ children, ...props }: React.HTMLAttributes<HTMLDivElement>) => <div {...props}>{children}</div> },
}));

const { mockUiState, mockUseMessage, allowFrom, settings, proxy } = vi.hoisted(() => ({
  mockUiState: {
    activeFolder: "INBOX",
    selectedMessageUid: 1 as number | null,
    mobilePanelView: "reading",
    effectiveAnimationMode: "off",
    conversationView: false,
    markReadDelay: -1,
    readingBodyMode: "html",
    readingShowHeaders: false,
    selectMessage: vi.fn(),
    setReadingBodyMode: vi.fn(),
    toggleReadingBodyMode: vi.fn(),
    toggleReadingShowHeaders: vi.fn(),
  },
  mockUseMessage: vi.fn(),
  allowFrom: vi.fn(),
  settings: { value: { mode: "known", proxy_available: true, senders: [] as string[] } },
  proxy: { on: true },
}));

vi.mock("@tanstack/react-query", () => ({
  useQueryClient: () => ({
    invalidateQueries: vi.fn(),
    getQueryData: () => ({ folders: [{ name: "INBOX" }] }),
    setQueryData: (key: unknown[], update: (data: unknown) => unknown) => {
      const shown = mockUseMessage(...key.slice(1));
      mockUseMessage.mockReturnValue({ ...shown, data: update(shown.data) });
    },
  }),
}));
vi.mock("@/stores/useUiStore", () => {
  const useUiStore = (selector: (state: typeof mockUiState) => unknown) => selector(mockUiState);
  useUiStore.getState = () => mockUiState;
  return { useUiStore };
});
vi.mock("@/stores/useAuthStore", () => ({
  useAuthStore: (selector: (state: { activeAccountId: string }) => unknown) => selector({ activeAccountId: "acc-1" }),
}));
vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => false }));
vi.mock("@/hooks/useRemoteImages", () => ({
  useRemoteImageSettings: () => ({ data: settings.value }),
  useAllowImagesFrom: () => ({ mutate: allowFrom, isPending: false }),
}));
vi.mock("@/hooks/useMessages", () => ({
  useMessage: mockUseMessage,
  useUpdateFlags: () => ({ mutate: vi.fn() }),
  prefetchNextMessage: vi.fn(),
}));
vi.mock("@/hooks/usePgp", () => ({
  usePgpKeys: () => ({ data: null }),
  useServerHealth: () => ({ data: undefined }),
  useServerCapability: (cap: string) => (cap === "image_proxy" ? proxy.on : false),
}));
vi.mock("../EmailRenderer", async () => {
  const { hasRemoteResources } = await import("@/lib/remoteResources");
  return {
    EmailRenderer: ({
      blockRemoteResources,
      blockProxiedImages,
      shownTrackers,
    }: {
      blockRemoteResources?: boolean;
      blockProxiedImages?: boolean;
      shownTrackers?: ReadonlyMap<number, unknown>;
    }) => (
      <div
        data-testid="email-renderer"
        data-block-remote={String(!!blockRemoteResources)}
        data-block-proxied={String(!!blockProxiedImages)}
        data-shown-trackers={[...(shownTrackers?.keys() ?? [])].join()}
      />
    ),
    hasRemoteResources,
  };
});
vi.mock("../ThreadView", () => ({ ThreadView: () => null }));
vi.mock("../InviteCard", () => ({ InviteCard: () => null }));
vi.mock("@/hooks/useSenderImage", () => ({ useSenderImage: () => undefined }));
vi.mock("@/hooks/useDisplayPreferences", () => ({ useDisplayPreferences: () => ({ data: {} }) }));
// The offer to translate (TranslateBar.test.tsx) is not what is tested here.
vi.mock("../ReadingPane/TranslateBar", () => ({
  TranslatableBody: ({ html, text, children }: { html: string | null; text: string | null; children: (b: { html: string | null; text: string | null }) => import("react").ReactNode }) =>
    children({ html, text }),
}));
vi.mock("../ReadingPane/index", () => ({
  AddressChip: ({ address }: { address: string }) => <span>{address}</span>,
  AddressList: () => null,
  AttachmentPreviewer: () => null,
  HeaderSkeleton: () => null,
  BodySkeleton: () => null,
  formatFileSize: (size: number) => `${size} B`,
  humanizeDate: () => "date",
  UnsubscribeButton: () => null,
}));

import { ReadingPane } from "../ReadingPane";
import { useRemoteContentStore } from "@/stores/useRemoteContentStore";

function show(uid: number, remoteImages: "load" | "ask" | undefined, shownTrackers: number[] = []) {
  mockUiState.selectedMessageUid = uid;
  mockUseMessage.mockReturnValue({
    data: {
      uid,
      folder_id: "inbox-id",
      folder_name: "INBOX",
      subject: "News",
      from_address: "news@shop.example",
      from_name: "Shop",
      to_addresses: [],
      cc_addresses: [],
      date: "2026-03-14T00:00:00Z",
      flags: ["\\Seen"],
      html: '<p>Hi</p><img src="/api/img/u/1/s/x">',
      text: "Hi",
      raw_headers: "",
      attachments: [],
      thread: [],
      remote_images: remoteImages,
      blocked_trackers: [0, 1].map((n) => ({
        url: `https://t.example.com/${n}.gif`,
        host: "t.example.com",
        service: null,
        kind: "pixel",
        image: `/api/img/u/1/s/${n}`,
        shown: shownTrackers.includes(n),
        width: null,
        height: null,
      })),
    },
    isPending: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
  });
}

const renderer = () => screen.getByTestId("email-renderer");

describe("ReadingPane remote images", () => {
  beforeEach(() => {
    allowFrom.mockReset();
    proxy.on = true;
    settings.value = { mode: "known", proxy_available: true, senders: [] };
    useRemoteContentStore.setState({ allowed: new Set() });
  });

  it("allowed by the setting: through the proxy, no banner", () => {
    show(1, "load");
    render(<ReadingPane />);
    expect(renderer().dataset.blockProxied).toBe("false");
    expect(screen.queryByRole("button", { name: "Show images" })).toBeNull();
  });

  it("held back: the proxied images wait for Show images, which loads them", () => {
    show(2, "ask");
    const { rerender } = render(<ReadingPane />);
    expect(renderer().dataset.blockProxied).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Show images" }));
    rerender(<ReadingPane />);
    expect(renderer().dataset.blockProxied).toBe("false");
    expect(renderer().dataset.blockRemote).toBe("false");
    expect(screen.queryByRole("button", { name: "Show images" })).toBeNull();
  });

  it("Always show images from this sender adds it to the allow list and shows them", () => {
    show(3, "ask");
    allowFrom.mockImplementation((_entry: string, opts: { onSuccess: () => void }) => opts.onSuccess());
    const { rerender } = render(<ReadingPane />);
    fireEvent.click(screen.getByRole("button", { name: "Always show images from this sender" }));
    expect(allowFrom).toHaveBeenCalledWith("news@shop.example", expect.anything());
    rerender(<ReadingPane />);
    expect(renderer().dataset.blockProxied).toBe("false");
  });

  it("is only offered where the allow list counts", () => {
    settings.value = { mode: "never", proxy_available: true, senders: [] };
    show(4, "ask");
    render(<ReadingPane />);
    expect(screen.getByRole("button", { name: "Show images" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Always show images from this sender" })).toBeNull();
  });

  it("shows a blocked tracker when asked, and again when the message is opened later", () => {
    show(6, "load");
    const { rerender } = render(<ReadingPane />);
    fireEvent.click(screen.getByRole("button", { name: "2 trackers blocked" }));
    fireEvent.click(screen.getByRole("button", { name: /^t\.example\.com/ }));
    fireEvent.click(screen.getAllByRole("button", { name: "Show" })[1]);
    rerender(<ReadingPane />);
    expect(renderer().dataset.shownTrackers).toBe("1");

    show(7, "load");
    rerender(<ReadingPane />);
    expect(renderer().dataset.shownTrackers).toBe("");
    // The server has it in its image cache.
    show(6, "load", [1]);
    rerender(<ReadingPane />);
    expect(renderer().dataset.shownTrackers).toBe("1");
  });

  it("without the proxy: blocked by default, and Show images loads them", () => {
    proxy.on = false;
    show(5, "ask");
    const { rerender } = render(<ReadingPane />);
    expect(renderer().dataset.blockRemote).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Show images" }));
    rerender(<ReadingPane />);
    expect(renderer().dataset.blockRemote).toBe("false");
  });
});
