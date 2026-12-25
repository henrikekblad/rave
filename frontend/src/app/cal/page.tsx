"use client";

import { PublicCalendarPage } from "@/components/booking/PublicCalendarPage";

/**
 * A calendar's share link (#263): served at `/c/<token>` (exported as
 * cal.html); it reads the token from the address.
 */
export default function CalPage() {
  return <PublicCalendarPage />;
}
