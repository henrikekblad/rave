/** Booking pages and calendar share links (#263, backend `crate::booking`). */

export type BookingMode = "free" | "slots";
export type BookingAudience = "public" | "server" | "both" | "listed";
export type LinkLevel = "busy" | "titles" | "full";
/** Who hosts a free-times page (#331): the owner alone, everyone, or one of a team in turn. */
export type BookingTeam = "none" | "collective" | "round_robin";

/** One stretch of a weekday (0 = Monday): opening hours, or one slot. */
export interface WeeklySpan {
  day: number;
  start: string;
  end: string;
}

export interface BookingRules {
  time_zone: string;
  weekly: WeeklySpan[];
  durations: number[];
  step: number;
  buffer_before: number;
  buffer_after: number;
  min_notice: number;
  horizon_days: number;
  busy_calendars: string[];
  capacity: number;
  max_per_week: number | null;
  max_per_month: number | null;
  max_open: number | null;
  approval: boolean;
  team: BookingTeam;
}

/** A page as its owner sees it. */
export interface BookingPage {
  id: number;
  slug: string;
  calendar_id: number;
  mode: BookingMode;
  title: string;
  description: string;
  enabled: boolean;
  audience: BookingAudience;
  allowed: string[];
  rules: BookingRules;
  created_at: number;
  updated_at: number;
  /** `/b/<slug>`, below the app's address. */
  path: string;
}

/** A page in the owner's list, with its bookings to come. */
export interface ListedBookingPage extends BookingPage {
  /** Bookings not over yet that hold a place (approved or waiting for approval). */
  coming: number;
  /** Of those, waiting for the owner's approval. */
  pending: number;
}

export interface CalendarLink {
  id: number;
  token: string;
  calendar_id: number;
  level: LinkLevel;
  created_at: number;
  last_used_at: number | null;
  /** `/c/<token>` */
  path: string;
  /** `/api/public/calendar/<token>/calendar.ics` */
  feed: string;
}

export interface BookingPagesResponse {
  pages: ListedBookingPage[];
  links: CalendarLink[];
  /** People with the link may book (CALENDAR_PUBLIC_PAGES and a public address). */
  public: boolean;
  /** Share links can be made (CALENDAR_PUBLIC_PAGES). */
  links_on: boolean;
  /** The address links are under (WEBAUTHN_RP_ORIGIN and BASE_PATH), if set. */
  base: string | null;
}

export interface Slot {
  start: string;
  end: string;
  left: number;
}

export type BookingStatus = "unverified" | "pending" | "confirmed" | "cancelled" | "declined" | "expired";

/** A booking as its booker (or owner) sees it. */
export interface BookingView {
  id: string;
  start: string;
  end: string;
  status: BookingStatus;
  name: string;
  email: string;
  note: string;
  cancelled_by: "booker" | "owner" | null;
  page_title: string;
  page_slug: string;
  mode: BookingMode;
  durations: number[];
  /** Can still be cancelled or moved. */
  open: boolean;
}

export interface OwnerBooking extends BookingView {
  booker_login: string | null;
  event_id: string | null;
  /** On a team page: the hosts it went to (logins). */
  hosts: string[];
}

/** Someone the owner invited to host a team page, as the owner sees them. */
export interface TeamMember {
  login: string;
  status: "invited" | "accepted";
  invited_at: number;
  accepted_at: number | null;
}

/** A team page the user was invited to host, as they see it. */
export interface HostTeam {
  page_slug: string;
  owner_login: string;
  page_title: string;
  member_login: string;
  status: "invited" | "accepted";
  /** The user's own calendar bookings go into (once accepted). */
  calendar_id: number | null;
  /** Their other calendars block times too. */
  busy_all: boolean;
  invited_at: number;
  accepted_at: number | null;
}

/** A page as a visitor sees it. */
export interface PublicPageView {
  title: string;
  description: string;
  mode: BookingMode;
  owner_name: string;
  time_zone: string;
  durations: number[];
  duration: number;
  approval: boolean;
  team: BookingTeam;
  anonymous: boolean;
  sign_in_required: boolean;
  may_book: boolean;
  signed_in: boolean;
  from: string;
  to: string;
  until: string;
  slots: Slot[];
  mine: BookingView[];
}

export interface Booked {
  status: BookingStatus;
  booking: BookingView;
}

/** An event (or busy block) as a share link shows it. */
export interface SharedCalendarEvent {
  start: string;
  end: string;
  all_day: boolean;
  status: string;
  title?: string;
  location?: string;
  description?: string;
  meeting_url?: string;
}

export interface SharedCalendarView {
  name: string;
  level: LinkLevel;
  time_zone: string;
  from: string;
  to: string;
  events: SharedCalendarEvent[];
}
