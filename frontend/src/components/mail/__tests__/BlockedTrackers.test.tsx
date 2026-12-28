import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { BlockedTrackersMark } from "../ReadingPane/BlockedTrackers";

const trackers = [
  { url: "https://u1.list-manage.com/track/open.php?u=1", host: "u1.list-manage.com", service: "Mailchimp" },
  { url: "https://t.example.com/a.gif", host: "t.example.com", service: null },
  { url: "https://u1.list-manage.com/track/open.php?u=2", host: "u1.list-manage.com", service: "Mailchimp" },
];

describe("BlockedTrackersMark", () => {
  it("is left out when nothing was removed", () => {
    render(<BlockedTrackersMark trackers={undefined} />);
    expect(screen.queryByTestId("blocked-trackers-mark")).toBeNull();
  });

  it("shows the number, and the addresses by host as text on click", () => {
    render(<BlockedTrackersMark trackers={trackers} />);
    const mark = screen.getByRole("button", { name: "3 trackers blocked" });
    expect(mark.textContent).toBe("3");
    fireEvent.click(mark);

    const popover = screen.getByRole("dialog");
    const lists = popover.querySelectorAll("ul");
    expect([...lists].map((ul) => [...ul.children].map((li) => li.textContent))).toEqual([
      [trackers[0].url, trackers[2].url],
      [trackers[1].url],
    ]);
    expect(screen.getByText("u1.list-manage.com").textContent).toBe("u1.list-manage.com · Mailchimp");
    // Opening or loading one would tell the sender.
    expect(popover.querySelector("a, img")).toBeNull();
  });
});
