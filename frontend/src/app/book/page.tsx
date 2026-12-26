"use client";

import { PublicBookingPage } from "@/components/booking/PublicBookingPage";

/**
 * A booking page (#263): the server serves this page at `/b/<slug>`
 * (exported as book.html); it reads the slug from the address.
 */
export default function BookPage() {
  return <PublicBookingPage />;
}
