import type { Metadata } from "next";

// A meeting poll (#328): never indexed, and the slug in its address (and a
// personal link's fragment) never sent on as a referrer.
export const metadata: Metadata = {
  title: "Rave",
  robots: { index: false, follow: false, nocache: true },
  referrer: "no-referrer",
  openGraph: null,
  twitter: null,
};

export default function PollLayout({ children }: { children: React.ReactNode }) {
  return children;
}
