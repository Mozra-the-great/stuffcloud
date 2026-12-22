/** The media query that is true when the device can be touched at all, also next to a mouse (a laptop with a touch screen). */
export const TOUCH_SCREEN = '(any-pointer: coarse)';

/**
 * Tells `onChange` whether the device has a touch screen, now and whenever that changes (a detachable
 * screen); returns the function that stops watching. A browser that cannot answer is taken for one without.
 */
export function watchTouchScreen(onChange: (touch: boolean) => void): () => void {
  if (typeof window.matchMedia !== 'function') {
    onChange(false);
    return () => undefined;
  }
  const query = window.matchMedia(TOUCH_SCREEN);
  const update = (): void => {
    onChange(query.matches);
  };
  update();
  query.addEventListener('change', update);
  return () => {
    query.removeEventListener('change', update);
  };
}

/**
 * Whether the crop frame takes the pointer. A frame that does also takes the swipe of a finger (its
 * `touch-action` is `none`), and the browser decides that when the finger lands, before any event. So
 * on a touch screen the frame lies still until a mouse or a pen hovers over the preview or the visitor asks for it.
 */
export function frameTakesPointer(state: {
  readonly touchScreen: boolean;
  readonly hovering: boolean;
  readonly byTouch: boolean;
}): boolean {
  return !state.touchScreen || state.hovering || state.byTouch;
}

/** Whether this pointer hovers before it presses: a mouse or a pen, not a finger. */
export function hovers(event: { readonly pointerType: string }): boolean {
  return event.pointerType !== 'touch';
}
