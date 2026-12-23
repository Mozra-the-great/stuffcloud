/**
 * Runs `work` and gives the focus back to the element that had it, when `work` left it nowhere: a button
 * that is disabled while it works loses the focus, and a keyboard user would start again at the top.
 */
export async function keepingFocus<Result>(work: () => Promise<Result>): Promise<Result> {
  const before = document.activeElement;
  const result = await work();
  if (document.activeElement === document.body && before instanceof HTMLElement) {
    before.focus();
  }
  return result;
}
