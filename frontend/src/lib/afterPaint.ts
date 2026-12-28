/**
 * Run `fn` once the browser has painted what is being rendered now: the next
 * animation frame, then a task after it (rAF callbacks run before that frame's
 * paint). Work that can wait a frame (opening the newest message beside a
 * folder just shown) goes there, so it does not hold back the paint. In a
 * hidden tab (no frames) and without requestAnimationFrame it runs in a task.
 * Returns a function that cancels it.
 */
export function afterPaint(fn: () => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  if (typeof requestAnimationFrame !== "function" || (typeof document !== "undefined" && document.visibilityState === "hidden")) {
    timer = setTimeout(fn, 0);
    return () => clearTimeout(timer);
  }
  let frame: number | null = requestAnimationFrame(() => {
    frame = null;
    timer = setTimeout(fn, 0);
  });
  return () => {
    if (frame !== null) cancelAnimationFrame(frame);
    clearTimeout(timer);
  };
}
