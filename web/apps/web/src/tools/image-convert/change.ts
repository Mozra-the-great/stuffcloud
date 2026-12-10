/** How the size of a file changed: by how many percent (whole), or not noticeably. */
export type Change =
  { readonly kind: 'smaller' | 'larger'; readonly percent: number } | { readonly kind: 'same' };

/** The change from `before` to `after` bytes; less than half a percent in either direction is "the same". */
export function describeChange(before: number, after: number): Change {
  if (before <= 0) {
    return { kind: 'same' };
  }
  const percent = Math.round((Math.abs(after - before) / before) * 100);
  if (percent === 0) {
    return { kind: 'same' };
  }
  // Stryker disable next-line EqualityOperator: `percent` is above 0 here, so `after` differs from `before` and `<=` decides the same.
  return { kind: after < before ? 'smaller' : 'larger', percent };
}
