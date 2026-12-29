import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { insertShownTrackers, dropTrackerMarkers } from "@/lib/blockedTrackers";
import type { BlockedTracker } from "@/types/generated/BlockedTracker";
import { BlockedTrackersMark } from "../ReadingPane/BlockedTrackers";

const none = new Map<number, BlockedTracker>();
const image = { image: "/api/img/u/1/s/x", shown: false, width: null, height: null };
const trackers: BlockedTracker[] = [
  { url: "https://u1.list-manage.com/track/open.php?u=1", host: "u1.list-manage.com", service: "Mailchimp", kind: "address", ...image },
  { url: "https://t.example.com/a.gif", host: "t.example.com", service: null, kind: "pixel", ...image },
  { url: "https://u1.list-manage.com/track/open.php?u=2", host: "u1.list-manage.com", service: "Mailchimp", kind: "address", ...image },
];

describe("BlockedTrackersMark", () => {
  it("is left out when nothing was removed", () => {
    render(<BlockedTrackersMark trackers={undefined} shown={none} />);
    expect(screen.queryByTestId("blocked-trackers-mark")).toBeNull();
  });

  it("lists the hosts on click, and each host's addresses as text when opened", () => {
    render(<BlockedTrackersMark trackers={trackers} shown={none} />);
    const mark = screen.getByRole("button", { name: "3 trackers blocked" });
    expect(mark.textContent).toBe("3");
    fireEvent.click(mark);

    const popover = screen.getByRole("dialog");
    const mailchimp = screen.getByRole("button", { name: /^u1\.list-manage\.com/ });
    expect(mailchimp.textContent).toBe("u1.list-manage.com · Mailchimp2");
    expect(popover.textContent).not.toContain(trackers[0].url);
    fireEvent.click(mailchimp);
    expect(popover.textContent).not.toContain(trackers[1].url);
    fireEvent.click(screen.getByRole("button", { name: "t.example.com" }));
    expect([...popover.querySelectorAll("ul ul")].map((ul) => [...ul.children].map((li) => li.textContent))).toEqual([
      [`Possible tracker${trackers[0].url}`, `Possible tracker${trackers[2].url}`],
      [`Tiny image${trackers[1].url}`],
    ]);
    // Opening or loading one would tell the sender.
    expect(popover.querySelector("a, img")).toBeNull();
    // Nowhere to show one while the plain text is on screen: what they are instead.
    expect(screen.queryByRole("button", { name: "Show" })).toBeNull();
    expect(screen.queryByText(/^Showing an image can tell/)).toBeNull();
    expect(screen.getByText(/^Images that can tell the sender/)).toBeTruthy();

    fireEvent.click(mailchimp);
    expect(popover.textContent).not.toContain(trackers[0].url);
  });

  it("shows the one asked for, by its place in the message's list", () => {
    const onShow = vi.fn();
    const { rerender } = render(<BlockedTrackersMark trackers={trackers} shown={none} onShow={onShow} />);
    fireEvent.click(screen.getByRole("button", { name: "3 trackers blocked" }));
    fireEvent.click(screen.getByRole("button", { name: /^u1\.list-manage\.com/ }));
    // As text, not a tooltip: phones have no hover.
    expect(screen.getByText(/^Showing an image can tell the sender/)).toBeTruthy();
    expect(screen.queryByText(/^Images that can tell/)).toBeNull();
    // Grouped by host: the second row is the third tracker.
    fireEvent.click(screen.getAllByRole("button", { name: "Show" })[1]);
    expect(onShow).toHaveBeenCalledExactlyOnceWith(2, trackers[2]);

    rerender(<BlockedTrackersMark trackers={trackers} shown={new Map([[2, trackers[2]]])} onShow={onShow} />);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Shown" }).disabled).toBe(true);
    expect(screen.getAllByRole("button", { name: "Show" })).toHaveLength(1);
  });

  it("offers nothing for an address that cannot be loaded", () => {
    const broken = { ...trackers[0], url: "https://[bad/o.gif", host: "", service: null };
    render(<BlockedTrackersMark trackers={[broken]} shown={none} onShow={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "1 tracker blocked" }));
    fireEvent.click(screen.getByRole("button", { name: broken.url }));
    expect(screen.getByText("Possible tracker")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Show" })).toBeNull();
  });
});

describe("tracker markers", () => {
  const html = "<p>a<span data-blocked-tracker=0></span>b<span data-blocked-tracker=1></span></p>";
  const parse = (source: string) => new DOMParser().parseFromString(source, "text/html");
  const shown = new Map([[1, { ...trackers[1], image: "/api/img/u/1/s/y", width: 200, height: 80 }]]);

  it("puts only the shown image back, once, at the message's size", () => {
    const doc = parse(html);
    insertShownTrackers(doc, shown, false);
    insertShownTrackers(doc, shown, false);
    expect(doc.querySelectorAll("img")).toHaveLength(1);
    const img = doc.querySelector("img")!;
    expect(img.previousSibling?.textContent).toBe("b");
    expect(["src", "width", "height"].map((name) => img.getAttribute(name))).toEqual(["/api/img/u/1/s/y", "200", "80"]);
  });

  it("puts the image itself in while the message may not load from the proxy", async () => {
    const fetched = vi.spyOn(globalThis, "fetch").mockImplementation(
      async () => new Response("x", { headers: { "content-type": "image/png" } }),
    );
    try {
      const doc = parse(html);
      insertShownTrackers(doc, shown, true);
      await vi.waitFor(() => expect(doc.querySelector("img")!.getAttribute("src")).toBe("data:image/png;base64,eA=="));
      expect(fetched).toHaveBeenCalledExactlyOnceWith("/api/img/u/1/s/y");

      fetched.mockImplementation(async () => new Response("<p>gone</p>", { status: 404 }));
      const missing = parse(html);
      insertShownTrackers(missing, shown, true);
      await vi.waitFor(() => expect(missing.querySelector("img")!.getAttribute("src")).toBe("data:,"));
    } finally {
      fetched.mockRestore();
    }
  });

  it("does not let a marker inside an attribute or a comment turn into tags", () => {
    const marker = "<span data-blocked-tracker=1></span>";
    const forged = `<div title="${marker}<a href='https://paypa1.example'>Sign in</a>">Hi</div><!-- ${marker} -->`;
    const doc = parse(forged);
    const before = doc.body.innerHTML;
    insertShownTrackers(doc, shown, false);
    expect(doc.body.innerHTML).toBe(before);
    expect(doc.querySelector("a, img")).toBeNull();
  });

  it("keeps what follows a marker cut open by the size limit", () => {
    const doc = parse("<p>a</p><span data-blocked-tracker=1><div>Clipped</div>");
    insertShownTrackers(doc, shown, false);
    expect(doc.querySelector("img")).not.toBeNull();
    expect(doc.body.textContent).toContain("Clipped");
  });

  it("leaves none in quoted mail", () => {
    expect(dropTrackerMarkers(html)).toBe("<p>ab</p>");
  });
});
