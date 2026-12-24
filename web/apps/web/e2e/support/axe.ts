import type { ElementHandle, Frame, Page } from '@playwright/test';
import axe, { type AxeResults, type FrameContextObject, type RunOptions } from 'axe-core';
import type { A11yRunner } from './a11y.ts';
import { formatViolations, GATE_TAGS } from './axe-report.ts';

/** What `axe.finishRun` takes: one entry per frame, a frame before the frames inside it. */
type PartialResults = Parameters<typeof axe.finishRun>[0];

/** axe as a script for a frame. */
const AXE_SCRIPT = axe.source;

/**
 * In Chromium a frame whose own scripts are off (`<iframe sandbox>`) runs what Playwright evaluates, but no
 * event listener, and what axe says about it could not be relied on.
 */
function scriptsRun(): boolean {
  let ran = false;
  const target = document.createElement('div');
  target.addEventListener('axe', () => {
    ran = true;
  });
  target.dispatchEvent(new Event('axe'));
  return ran;
}

/** Scans one frame and then the frames inside it, in the order `axe.finishRun` expects. */
async function scanFrame(
  frame: Frame,
  context: FrameContextObject,
  options: RunOptions,
): Promise<PartialResults> {
  if (!(await frame.evaluate(scriptsRun))) {
    throw new Error(`axe cannot scan the frame ${frame.url()}: its scripts are off`);
  }
  await frame.evaluate(AXE_SCRIPT);
  const { children, partial } = await frame.evaluate(
    async (args) => {
      const { axe: inPage } = window as unknown as { axe: typeof axe };
      return {
        children: inPage.utils.getFrameContexts(args.context, args.options),
        partial: await inPage.runPartial(args.context, args.options),
      };
    },
    { context, options },
  );
  const partials: PartialResults = [partial];
  for (const { frameSelector, frameContext } of children) {
    const element = await frame.evaluateHandle(
      (selector) => (window as unknown as { axe: typeof axe }).axe.utils.shadowSelect(selector),
      frameSelector,
    );
    const child = await (element as ElementHandle<Element | null>).asElement()?.contentFrame();
    if (child === null || child === undefined) {
      throw new Error(`axe cannot scan a frame of ${frame.url()}: it is gone`);
    }
    partials.push(...(await scanFrame(child, frameContext, options)));
  }
  return partials;
}

/**
 * Runs the rules of `GATE_TAGS` on the page and on every frame in it, those of another origin as well.
 *
 * This is the protocol of `@axe-core/playwright` (axe's `runPartial` in each frame, then `finishRun`) with
 * one difference: `finishRun` runs here, in Node. It only merges the results and needs no document, but
 * the package opens a new blank page for it, once per scan, and Firefox now and then stopped answering
 * in that page until the test timed out (#381, e2e/README.md).
 */
export async function scan(page: Page): Promise<AxeResults> {
  const options: RunOptions = { runOnly: { type: 'tag', values: [...GATE_TAGS] } };
  return axe.finishRun(
    await scanFrame(page.mainFrame(), { include: [], exclude: [] }, options),
    options,
  );
}

/**
 * The axe runner of the a11y gate (`createA11yGate` in `a11y.ts`): scans the page as it is on
 * screen, in the real browser (contrast, focusability and the accessibility tree are only
 * meaningful there), and throws with a readable report when a rule is violated. Zero violations
 * is the bar, whatever the impact: nothing is waved through as "minor".
 */
export function createAxeRunner(): A11yRunner {
  return async (page, label): Promise<void> => {
    const report = formatViolations(label, (await scan(page)).violations);
    if (report !== '') {
      throw new Error(report);
    }
  };
}
