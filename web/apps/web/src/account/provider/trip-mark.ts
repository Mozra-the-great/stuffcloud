/**
 * The entry in the storage of this tab about the way to the provider of single sign-on. The shell ends a trip as soon
 * as it shows a page of the app, so this module has only what that needs; `trip.ts` has the rest.
 */

export const TRIP_KEY = 'stuffcloud.provider-trip';

/** What is left of a trip that has ended. */
export const OVER = 'over';

/**
 * Ends the trip of this tab, if it began one, and leaves a mark that there was one. Answers what was kept; `null`
 * without any.
 */
export function endTrip(win: Window = window): string | null {
  let kept: string | null = null;
  try {
    kept = win.sessionStorage.getItem(TRIP_KEY);
    if (kept !== null) {
      // First gone, then marked: a storage that is full must not keep the trip for a second return.
      win.sessionStorage.removeItem(TRIP_KEY);
      win.sessionStorage.setItem(TRIP_KEY, OVER);
    }
  } catch {
    // No storage, or a full one: then nothing is kept in it either.
  }
  return kept;
}
