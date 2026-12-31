import { fireEvent, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { RecipientInput } from "../RecipientInput";

vi.mock("@/hooks/useAutocomplete", () => ({ useAutocomplete: () => ({ results: [] }) }));

function Field({ initial, onValue }: { initial: string; onValue: (v: string) => void }) {
  const [value, setValue] = useState(initial);
  return (
    <RecipientInput
      value={value}
      onChange={(v) => {
        setValue(v);
        onValue(v);
      }}
    />
  );
}

describe("RecipientInput: fixing a chip", () => {
  it("takes a clicked chip back into the field as text", () => {
    const onValue = vi.fn();
    renderWithIntl(<Field initial="alice@example.com, bob@" onValue={onValue} />);
    fireEvent.click(screen.getByRole("button", { name: /bob@ is not a valid address/ }));
    expect(onValue).toHaveBeenLastCalledWith("alice@example.com");
    expect((screen.getByRole("textbox") as HTMLInputElement).value).toBe("bob@");
  });

  it("marks only the invalid chip as wrong", () => {
    renderWithIntl(<Field initial="alice@example.com, bob@" onValue={() => undefined} />);
    expect(screen.getByRole("button", { name: "Edit alice@example.com" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /bob@ is not a valid address/ })).toBeTruthy();
  });

  it("Left in the empty field brings the last chip back as text", () => {
    const onValue = vi.fn();
    renderWithIntl(<Field initial="alice@example.com, bob@example.com" onValue={onValue} />);
    const input = screen.getByRole("textbox") as HTMLInputElement;
    fireEvent.keyDown(input, { key: "ArrowLeft" });
    expect(onValue).toHaveBeenLastCalledWith("alice@example.com");
    expect(input.value).toBe("bob@example.com");
  });

  it("Backspace in the empty field still removes the last chip", () => {
    const onValue = vi.fn();
    renderWithIntl(<Field initial="alice@example.com, bob@example.com" onValue={onValue} />);
    const input = screen.getByRole("textbox") as HTMLInputElement;
    fireEvent.keyDown(input, { key: "Backspace" });
    expect(onValue).toHaveBeenLastCalledWith("alice@example.com");
    expect(input.value).toBe("");
  });

  it("keeps text being typed when another chip is clicked", () => {
    const onValue = vi.fn();
    renderWithIntl(<Field initial="alice@example.com" onValue={onValue} />);
    const input = screen.getByRole("textbox") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "carol@example.com" } });
    fireEvent.click(screen.getByRole("button", { name: "Edit alice@example.com" }));
    expect(onValue).toHaveBeenLastCalledWith("carol@example.com");
    expect(input.value).toBe("alice@example.com");
  });
});
