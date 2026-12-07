import { useQuery } from "@tanstack/react-query";
import { apiGet, apiLinkUrl } from "@/lib/api";

type PhotosResponse = { photos: Record<string, { id: string; v: string }> };

/** The URL of a contact's photo (`version` changes with it, so the browser keeps it). */
export function contactPhotoUrl(id: string, version: string): string {
  return apiLinkUrl(`/contacts/${encodeURIComponent(id)}/photo?v=${encodeURIComponent(version)}`);
}

/** The photos of senders: contacts' photos by each of their addresses (lower-case). */
export function useContactPhotos() {
  return useQuery({
    queryKey: ["contact-photos"],
    queryFn: ({ signal }) => apiGet<PhotosResponse>("/contacts/photos", signal),
    staleTime: 5 * 60_000,
    select: (r) => r.photos,
  });
}

/** The photo URL for `address` in `photos`, if its contact has one. */
export function photoFor(photos: PhotosResponse["photos"] | undefined, address: string | undefined): string | undefined {
  const hit = address ? photos?.[address.trim().toLowerCase()] : undefined;
  return hit ? contactPhotoUrl(hit.id, hit.v) : undefined;
}

/** The photo URL of the contact with `address`, if it has one. */
export function useSenderPhoto(address: string | undefined): string | undefined {
  return photoFor(useContactPhotos().data, address);
}
