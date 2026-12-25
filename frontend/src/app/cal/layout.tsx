import type { Metadata } from "next";

// A calendar's share link (#263): never indexed, the token never sent on as a referrer.
export const metadata: Metadata = {
  title: "Rave",
  robots: { index: false, follow: false, nocache: true },
  referrer: "no-referrer",
  openGraph: null,
  twitter: null,
};

export default function CalLayout({ children }: { children: React.ReactNode }) {
  return children;
}
