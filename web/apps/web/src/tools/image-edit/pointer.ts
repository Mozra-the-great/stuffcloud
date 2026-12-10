/** The media query that is true when the main pointer is a finger (a phone, a tablet), not a mouse or a pen. */
export const COARSE_POINTER = '(pointer: coarse)';

/**
 * Tells `onChange` whether the main pointer is a finger, now and whenever that changes (a tablet that gets
 * a mouse); returns the function that stops watching. A browser that cannot answer is taken for one with a
 * fine pointer.
 */
export function watchCoarsePointer(onChange: (coarse: boolean) => void): () => void {
  if (typeof window.matchMedia !== 'function') {
    onChange(false);
    return () => undefined;
  }
  const query = window.matchMedia(COARSE_POINTER);
  const update = (): void => {
    onChange(query.matches);
  };
  update();
  query.addEventListener('change', update);
  return () => {
    query.removeEventListener('change', update);
  };
}
