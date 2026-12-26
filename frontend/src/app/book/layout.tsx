import type { Metadata } from "next";

// A booking page (#263): never indexed, and the slug in its address (and the
// mailed links' fragments) never sent on as a referrer.
export const metadata: Metadata = {
  title: "Rave",
  robots: { index: false, follow: false, nocache: true },
  referrer: "no-referrer",
  openGraph: null,
  twitter: null,
};

export default function BookLayout({ children }: { children: React.ReactNode }) {
  return children;
}
