"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type { BookingMode, BookingPage, BookingPagesResponse, BookingRules, BookingView, CalendarLink, HostTeam, LinkLevel, OwnerBooking, BookingAudience, TeamMember } from "@/types/booking";

/*
 * Booking pages and share links of the user's own calendars (#263), and the
 * bookings the user made on pages of this server (My bookings).
 */

export const bookingKeys = {
  pages: ["booking-pages"] as const,
  bookings: (page: number) => ["booking-page-bookings", page] as const,
  mine: ["my-bookings"] as const,
  team: (page: number) => ["booking-page-team", page] as const,
  teams: ["booking-teams"] as const,
};

export function useBookingPages(enabled = true) {
  return useQuery({
    queryKey: bookingKeys.pages,
    enabled,
    queryFn: () => apiGet<BookingPagesResponse>("/calendar/booking-pages"),
    staleTime: 30_000,
  });
}

/** What the page form sends. */
export interface PageInput {
  calendar_id: number;
  mode: BookingMode;
  title: string;
  description: string;
  enabled: boolean;
  audience: BookingAudience;
  allowed: string[];
  rules: BookingRules;
}

export function useSaveBookingPage() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, input }: { id: number | null; input: PageInput }) =>
      id === null
        ? apiPost<BookingPage>("/calendar/booking-pages", { ...input })
        : apiPut<BookingPage>(`/calendar/booking-pages/${id}`, { ...input }),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.pages }),
  });
}

export function useDeleteBookingPage() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => apiDelete<void>(`/calendar/booking-pages/${id}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.pages }),
  });
}

export function usePageBookings(page: number | null) {
  return useQuery({
    queryKey: bookingKeys.bookings(page ?? 0),
    enabled: page !== null,
    queryFn: () => apiGet<{ bookings: OwnerBooking[] }>(`/calendar/booking-pages/${page}/bookings`),
  });
}

export function useBookingAction(page: number) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ booking, action }: { booking: string; action: "approve" | "decline" | "cancel" }) =>
      apiPost<BookingView>(`/calendar/booking-pages/${page}/bookings/${booking}/${action}`, {}),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: bookingKeys.bookings(page) });
      qc.invalidateQueries({ queryKey: ["calendar-events"] });
    },
  });
}

export function useCreateCalendarLink() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ calendar, level }: { calendar: number; level: LinkLevel }) => apiPost<CalendarLink>(`/calendar/calendars/${calendar}/links`, { level }),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.pages }),
  });
}

export function useDeleteCalendarLink() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => apiDelete<void>(`/calendar/links/${id}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.pages }),
  });
}

export function useMyBookings() {
  return useQuery({
    queryKey: bookingKeys.mine,
    queryFn: () => apiGet<{ bookings: BookingView[] }>("/my-bookings"),
  });
}

export function useCancelMyBooking() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => apiDelete<BookingView>(`/my-bookings/${id}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.mine }),
  });
}

/*
 * Team pages (#331): the owner invites users of this Rave to host a page;
 * an invited user accepts (choosing the calendar bookings go into),
 * changes that, or leaves, in their own settings.
 */

export function usePageTeam(page: number | null) {
  return useQuery({
    queryKey: bookingKeys.team(page ?? 0),
    enabled: page !== null,
    queryFn: () => apiGet<{ members: TeamMember[] }>(`/calendar/booking-pages/${page}/team`),
    select: (d) => d.members,
  });
}

export function useInviteHost(page: number) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (login: string) => apiPost<TeamMember>(`/calendar/booking-pages/${page}/team`, { login }),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.team(page) }),
  });
}

export function useRemoveHost(page: number) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (login: string) => apiDelete<void>(`/calendar/booking-pages/${page}/team/${encodeURIComponent(login)}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.team(page) }),
  });
}

export function useMyTeams() {
  return useQuery({
    queryKey: bookingKeys.teams,
    queryFn: () => apiGet<{ teams: HostTeam[] }>("/booking-teams"),
    select: (d) => d.teams,
  });
}

export function useAcceptTeam() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ slug, calendar_id, busy_all }: { slug: string; calendar_id: number; busy_all: boolean }) =>
      apiPut<HostTeam>(`/booking-teams/${slug}`, { calendar_id, busy_all }),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.teams }),
  });
}

export function useLeaveTeam() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (slug: string) => apiDelete<void>(`/booking-teams/${slug}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: bookingKeys.teams }),
  });
}
