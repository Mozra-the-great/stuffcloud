import { afterEach, describe, expect, it } from 'vitest';
import { CANCEL, focusFirst, PICK, START } from '../src/pdf/focus.ts';

afterEach(() => {
  document.body.innerHTML = '';
});

function page(html: string): void {
  document.body.innerHTML = html;
}

describe('focusFirst', () => {
  it('names the places a tool sends the focus to', () => {
    expect(START).toBe('[data-action="start"]');
    expect(CANCEL).toBe('[data-action="cancel"]');
    expect(PICK).toBe('[data-pick]');
  });

  it('focuses the first element that matches', async () => {
    page(
      '<button id="a" data-action="start">Start</button><button id="b" data-action="start">Other</button>',
    );
    await focusFirst(START);
    expect(document.activeElement?.id).toBe('a');
  });

  it('takes the next selector when the first matches nothing', async () => {
    page('<button id="pick" data-pick="">Choose</button>');
    await focusFirst(START, PICK);
    expect(document.activeElement?.id).toBe('pick');
  });

  it('skips a button that is disabled, so the focus is not thrown away on it', async () => {
    page(
      '<button id="start" data-action="start" disabled>Start</button><button id="pick" data-pick="">Choose</button>',
    );
    await focusFirst(START, PICK);
    expect(document.activeElement?.id).toBe('pick');
  });

  it('focuses an element that is not a button even if it carries the disabled attribute', async () => {
    page('<a id="link" data-action="start" href="#x" disabled>Go</a>');
    await focusFirst(START);
    expect(document.activeElement?.id).toBe('link');
  });

  it('leaves the focus alone when nothing matches', async () => {
    page('<button id="other">Other</button>');
    document.getElementById('other')?.focus();
    await focusFirst(START, PICK);
    expect(document.activeElement?.id).toBe('other');
    await focusFirst();
    expect(document.activeElement?.id).toBe('other');
  });

  it('waits for the page to apply what changed before it looks', async () => {
    page('<button id="start" data-action="start" disabled>Start</button>');
    const pending = focusFirst(START);
    document.getElementById('start')?.removeAttribute('disabled');
    await pending;
    expect(document.activeElement?.id).toBe('start');
  });
});
