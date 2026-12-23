import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { FileTags } from "@/components/files/parts";

const tags = [{ id: "t1", name: "Outside the EU: services bought from abroad", color: "#a78bfa" }];
const wrap = (ui: React.ReactElement) => render(ui);

describe("a file's tag chips", () => {
  it("keep to 8rem in lists", () => {
    wrap(<FileTags tags={tags as never} />);
    expect(screen.getByText(tags[0].name).closest(".max-w-32")).not.toBeNull();
  });

  it("grow to the line's width where there is room", () => {
    wrap(<FileTags tags={tags as never} wide />);
    const name = screen.getByText(tags[0].name);
    expect(name.closest(".max-w-32")).toBeNull();
    expect(name.closest(".max-w-full")).not.toBeNull();
  });
});
