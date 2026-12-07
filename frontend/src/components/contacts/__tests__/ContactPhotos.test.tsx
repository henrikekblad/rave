import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { InitialsAvatar, photoOf } from "../ContactCard";
import { photoFor } from "@/hooks/useContactPhotos";

describe("contact photos", () => {
  it("shows a contact's photo over its letter, and the letter when it does not load", () => {
    const src = photoOf({ id: "c 1", photo: "abc" });
    expect(src).toBe("/api/contacts/c%201/photo?v=abc");
    render(<InitialsAvatar name="Anna" email="anna@example.com" photo={src} />);
    const img = screen.getByTestId("avatar-photo");
    expect(img.getAttribute("src")).toBe(src);
    expect(img.getAttribute("alt")).toBe("");
    expect(screen.getByText("A")).toBeTruthy();
    fireEvent.error(img);
    expect(screen.queryByTestId("avatar-photo")).toBeNull();
    expect(screen.getByText("A")).toBeTruthy();
  });

  it("has no photo for a contact without one", () => {
    expect(photoOf({ id: "c1" })).toBeUndefined();
    render(<InitialsAvatar name="Bo" email="bo@example.com" photo={photoOf({ id: "c1" })} />);
    expect(screen.queryByTestId("avatar-photo")).toBeNull();
  });

  it("finds a sender's photo by address, in any case", () => {
    const photos = { "bo@example.com": { id: "c2", v: "v1" } };
    expect(photoFor(photos, " Bo@Example.com ")).toBe("/api/contacts/c2/photo?v=v1");
    expect(photoFor(photos, "anna@example.com")).toBeUndefined();
    expect(photoFor(undefined, "bo@example.com")).toBeUndefined();
  });
});
