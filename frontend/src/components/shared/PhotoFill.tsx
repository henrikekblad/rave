"use client";

import { useState } from "react";

/** A photo filling its round avatar (the parent is `relative overflow-hidden`);
 * nothing when there is none or it does not load, so the letter shows. */
export function PhotoFill({ src }: { src: string | undefined }) {
  const [failed, setFailed] = useState<string | null>(null);
  if (!src || failed === src) return null;
  return (
    // eslint-disable-next-line @next/next/no-img-element -- an API image, not a static asset
    <img
      src={src}
      alt=""
      aria-hidden="true"
      loading="lazy"
      decoding="async"
      draggable={false}
      onError={() => setFailed(src)}
      className="absolute inset-0 size-full rounded-full bg-background object-cover"
      data-testid="avatar-photo"
    />
  );
}
