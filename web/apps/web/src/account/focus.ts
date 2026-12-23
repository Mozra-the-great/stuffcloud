/**
 * Runs `work` and gives the focus back to the element that had it, when `work` left it nowhere: a button
 * that is disabled while it works loses the focus, and a keyboard user would start again at the top.
 * `still` says whether it is still this work that the visitor waits for; the focus is left alone otherwise.
 */
export async function keepingFocus<Result>(
  work: () => Promise<Result>,
  still: () => boolean = () => true,
): Promise<Result> {
  const before = document.activeElement;
  const result = await work();
  if (still() && document.activeElement === document.body && before instanceof HTMLElement) {
    before.focus();
  }
  return result;
}

/** Focuses the field `name` in `root`; of a group of radio buttons the chosen one, or the first. */
export function focusField(root: ParentNode | null | undefined, name: string): void {
  const fields = [...(root?.querySelectorAll<HTMLInputElement>(`[name="${name}"]`) ?? [])];
  (fields.find((field) => field.checked) ?? fields[0])?.focus();
}
