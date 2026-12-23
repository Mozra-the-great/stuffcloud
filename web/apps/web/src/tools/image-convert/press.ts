/**
 * Holds back what arrives late while the visitor presses something. A finished conversion adds a
 * button, a line or the ZIP link above other controls; if that happens between press and release, the
 * control moves away from under the pointer and the browser fires no click (the symptom of #325 and #279).
 */

export interface PressGate {
  /** Resolves at once, or, while a mouse button, pen or finger is down, after its click was handled. */
  readonly released: () => Promise<void>;
  /** Stops listening and lets everything through. */
  readonly stop: () => void;
}

/** How long after the release its click has been handled for sure (a touch screen sends it a moment later). */
export const CLICK_GRACE_MS = 50;

export function watchPresses(target: EventTarget): PressGate {
  const listeners = new AbortController();
  const { signal } = listeners;
  let waiting: (() => void)[] = [];
  let pressed = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const open = (): void => {
    pressed = false;
    for (const go of waiting) {
      go();
    }
    waiting = [];
  };
  const release = (): void => {
    clearTimeout(timer);
    timer = setTimeout(open, CLICK_GRACE_MS);
  };
  target.addEventListener(
    'pointerdown',
    (event) => {
      // A slider is held for as long as it is moved, and its visitor wants to see the result meanwhile; it needs no click.
      if (event.target instanceof HTMLInputElement && event.target.type === 'range') {
        return;
      }
      clearTimeout(timer);
      pressed = true;
    },
    { signal },
  );
  // A press can end outside the page (`blur`) or turn into a scroll (`pointercancel`).
  for (const end of ['pointerup', 'pointercancel', 'blur']) {
    target.addEventListener(end, release, { signal });
  }
  return {
    released: () =>
      pressed
        ? new Promise((resolve) => {
            waiting.push(resolve);
          })
        : Promise.resolve(),
    stop: () => {
      listeners.abort();
      clearTimeout(timer);
      open();
    },
  };
}
