"use client";

import { PublicPollPage } from "@/components/polls/PublicPollPage";

/**
 * A meeting poll (#328): the server serves this page at `/p/<slug>`
 * (exported as poll.html); it reads the slug from the address.
 */
export default function PollPage() {
  return <PublicPollPage />;
}
