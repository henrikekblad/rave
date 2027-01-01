/** Meeting polls (#328, backend `crate::polls`). */

export type PollAudience = "link" | "invited";
export type PollStatus = "open" | "closed" | "decided";
export type PollAnswer = "yes" | "maybe" | "no";

/** A proposed time with its answers counted. */
export interface PollOptionView {
  id: number;
  start: string;
  end: string;
  yes: number;
  maybe: number;
  no: number;
}

/** Answers by option id (JSON object keys are strings). */
export type PollAnswers = Record<string, PollAnswer>;

export interface PollCommentView {
  id: number;
  name: string;
  organizer: boolean;
  body: string;
  at: number;
}

/** A poll as a participant sees it. */
export interface PollView {
  slug: string;
  title: string;
  description: string;
  location: string;
  organizer: string;
  time_zone: string;
  audience: PollAudience;
  status: PollStatus;
  deadline: number | null;
  show_votes: boolean;
  chosen: number | null;
  options: PollOptionView[];
  participants: { id: number; name: string; answers: PollAnswers }[];
  answered: number;
  comments: PollCommentView[];
  me: {
    id: number;
    name: string;
    answers: PollAnswers;
    answered: boolean;
    invited: boolean;
    email: string | null;
    email_pending: boolean;
    hold: boolean;
    user: boolean;
  } | null;
  /** Options that overlap the signed-in user's own busy times. */
  busy: number[];
  signed_in: boolean;
  may_vote: boolean;
  public: boolean;
}

export interface Voted {
  ref: string | null;
  poll: PollView;
}

/** A poll's own fields, as the organiser's list and view have them. */
export interface PollBase {
  id: number;
  slug: string;
  calendar_id: number;
  title: string;
  description: string;
  location: string;
  time_zone: string;
  audience: PollAudience;
  show_votes: boolean;
  deadline: number | null;
  auto_pick: boolean;
  status: PollStatus;
  chosen_option: number | null;
  created_at: number;
  updated_at: number;
  path: string;
}

export interface PollSummary extends PollBase {
  options: number;
  participants: number;
  answered: number;
  /** The time picked, once one is. */
  picked: { start: string; end: string } | null;
  /** Voting is over without a time while one is still ahead: the organiser has a time to pick. */
  waiting: boolean;
}

export interface OwnerParticipant {
  id: number;
  name: string;
  email: string | null;
  email_pending: boolean;
  invited: boolean;
  required: boolean;
  user_login: string | null;
  answered_at: number | null;
  answers: PollAnswers;
}

export interface OwnerPoll extends PollBase {
  event_id: string | null;
  options: PollOptionView[];
  participants: OwnerParticipant[];
  comments: PollCommentView[];
}

export interface PollsResponse {
  polls: PollSummary[];
  public: boolean;
  base: string | null;
}

/** What the poll form sends. */
export interface PollInput {
  calendar_id: number;
  title: string;
  description: string;
  location: string;
  time_zone: string;
  audience: PollAudience;
  show_votes: boolean;
  deadline: string | null;
  auto_pick: boolean;
  options: { start: string; end: string }[];
}
