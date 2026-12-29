import type { BlockedTracker } from "@/types/generated/BlockedTracker";

/** Trackers the reader asked to see, by their index in the message's `blocked_trackers`. */
export type ShownTrackers = ReadonlyMap<number, BlockedTracker>;

/**
 * Put the images of `shown` back where the server left their markers
 * (`<span data-blocked-tracker=N></span>`); the others stay out. In the parsed
 * message, not its HTML: a marker the sender wrote inside an attribute or a
 * comment is text there, and must not turn into a tag.
 *
 * `held`: the message's images wait for Show images, and its CSP keeps the image
 * proxy out. The image is then fetched here and put in as a `data:` URI: allowing
 * its address would mean a new CSP, so loading the message again, which loses the
 * reader's zoom and place in it.
 */
export function insertShownTrackers(doc: Document, shown: ShownTrackers, held: boolean): void {
  for (const [index, tracker] of shown) {
    for (const marker of doc.querySelectorAll(`span[data-blocked-tracker="${index}"]`)) {
      const img = doc.createElement("img");
      if (tracker.width !== null) img.setAttribute("width", String(tracker.width));
      if (tracker.height !== null) img.setAttribute("height", String(tracker.height));
      if (held) void loadAsData(img, tracker.image);
      else img.src = tracker.image;
      // Beside it: a marker cut open by the size limit holds what follows.
      marker.before(img);
      marker.removeAttribute("data-blocked-tracker");
    }
  }
}

async function loadAsData(img: HTMLImageElement, src: string): Promise<void> {
  try {
    const res = await fetch(src);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const blob = await res.blob();
    img.src = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result as string);
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    });
  } catch {
    // An empty picture: shown as broken, as one the browser could not load.
    img.src = "data:,";
  }
}

/** The HTML without the markers, for a message written here (replies, forwards, drafts). */
export function dropTrackerMarkers(html: string): string {
  return html.replace(/<span data-blocked-tracker=\d+><\/span>/g, "");
}
