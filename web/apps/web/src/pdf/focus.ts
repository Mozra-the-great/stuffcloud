import { tick } from 'svelte';

/**
 * Puts the focus on the first element that matches `selector`, once the page has applied what the
 * visitor's last action changed (a button that was disabled, a list that went away). A control that
 * disappears or gets disabled under the focus would drop it to the page; a tool calls this so the
 * keyboard user stays where the next step is (docs/ACCESSIBILITY.md, focus rules).
 */
export async function focusFirst(...selectors: readonly string[]): Promise<void> {
  await tick();
  for (const selector of selectors) {
    const found = document.querySelector<HTMLElement>(selector);
    if (found !== null && !(found instanceof HTMLButtonElement && found.disabled)) {
      found.focus();
      return;
    }
  }
}

/** The start button of a tool, its cancel button and the button that picks files: the places the focus goes. */
export const START = '[data-action="start"]';
export const CANCEL = '[data-action="cancel"]';
export const PICK = '[data-pick]';
