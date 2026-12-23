import { screen, waitFor } from '@testing-library/svelte';
import { toast } from '@mozra-the-great/kern';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toolSwitches } from '../src/admin/tools.ts';
import { SWITCHED_OFF_KEY } from '../src/app/shown-tools.svelte.ts';
import { TOOL_ENTRIES } from '../src/app/tool-entries.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  group,
  json,
  problem,
  profile,
  signedIn,
  wrongFields,
  written,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { TOOLS } from './app-helpers.ts';

// The page with the tool switches (#39, ADR 0038).

const SETTING = '/settings/tools';
type Disabled = Parameters<ReturnType<typeof toolSwitches>['toDraft']>[0];
/** Ids as the server may send them, also ones this build does not know. */
const off = (...ids: string[]): NonNullable<Disabled> => ({
  disabled: ids as unknown as NonNullable<Disabled>['disabled'],
});

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe('the settings group', () => {
  const tools = toolSwitches(TOOLS, ['hidden', 'other']);

  it('has a switch for every tool, on unless the group names it', () => {
    const all = { 'merge-pdf': true, 'split-pdf': true, 'resize-image': true };
    expect(tools.toDraft(undefined)).toEqual({ ...all, hidden: true, other: true });
    expect(tools.toDraft(off('split-pdf', 'hidden', 'dropped'))).toEqual({
      ...all,
      'split-pdf': false,
      hidden: false,
      other: true,
    });
    expect(tools.check({})).toEqual({});
  });

  it('writes no id the build does not know, and keeps one that the build leaves out', () => {
    const draft = tools.toDraft(off('dropped', 'hidden', 'resize-image', 'merge-pdf'));
    expect(tools.toValue(draft)).toEqual(off('merge-pdf', 'resize-image', 'hidden'));
    expect(tools.defaults).toEqual(off());
    expect(tools.toValue(tools.toDraft(tools.defaults))).toEqual(off());
  });

  it('reads as the names of the tools', () => {
    const label = 'admin.tools.off';
    expect(tools.describe(undefined)).toEqual([{ label, text: 'Nothing' }]);
    expect(tools.describe(off('dropped', 'hidden'))).toEqual([{ label, text: 'Nothing' }]);
    expect(tools.describe(off('resize-image', 'merge-pdf'))).toEqual([
      { label, text: 'Merge PDFs, Resize image' },
    ]);
    i18n.setLocale('de');
    expect(tools.describe(off('split-pdf'))).toEqual([{ label, text: 'PDF teilen' }]);
  });

  it('knows its own answer', () => {
    expect(tools.api.parse({ disabled: ['jwt'] })).toEqual(off('jwt'));
    expect(tools.api.parse({ disabled: 'jwt' })).toBeUndefined();
  });
});

describe('the page', () => {
  const tool = (name: string): HTMLInputElement => screen.getByRole('switch', { name });
  const status = (): string =>
    document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
  const remembered = (): string | null => window.localStorage.getItem(SWITCHED_OFF_KEY);

  async function page(
    answer: Response,
    prepare: (server: FakeServer) => void = () => undefined,
  ): Promise<Opened> {
    const opened = open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on(`GET ${SETTING}`, answer);
        prepare(server);
      },
      '',
      'tools',
    );
    await screen.findByRole('heading', { level: 2, name: 'Setting' });
    return opened;
  }

  it('shows every tool of the build in its category, and the app follows what it reads', async () => {
    await page(group({ disabled: ['jwt', 'dropped'] }));
    expect(screen.getAllByRole('switch')).toHaveLength(TOOL_ENTRIES.length);
    expect(tool('JWT decoder').checked).toBe(false);
    expect(tool('Base64 encoder and decoder').checked).toBe(true);
    expect(screen.getByRole('group', { name: 'PDF' }).querySelectorAll('input')).toHaveLength(
      TOOL_ENTRIES.filter(({ category }) => category === 'pdf').length,
    );
    expect(remembered()).toBe('["jwt","dropped"]');
  });

  it('switches one off, without an id the server would refuse, and resets', async () => {
    const opened = await page(group({ disabled: ['jwt', 'dropped'] }), (server) => {
      server.on(
        `PUT ${SETTING}`,
        written('updated', { disabled: ['base64', 'jwt'] }),
        written('updated', { disabled: ['base64', 'jwt'] }),
      );
      server.on(`DELETE ${SETTING}`, json({ result: 'deleted', dry_run: false, diff: [] }));
    });
    const { user, server } = opened;
    await user.click(tool('Base64 encoder and decoder'));
    await press(user, 'Preview');
    await waitFor(() => {
      expect(status()).toMatch(/^Saving would change 1 setting/);
    });
    expect(remembered()).toBe('["jwt","dropped"]');
    await user.click(tool('Base64 encoder and decoder'));
    expect(status()).toBe('');
    await user.click(tool('Base64 encoder and decoder'));
    await press(user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(server.seen.at(-1)?.body).toBe('{"disabled":["base64","jwt"]}');
    expect(remembered()).toBe('["base64","jwt"]');
    await press(user, 'Reset to the default');
    await screen.findByText('Then every tool is on again.');
    await press(user, 'Reset');
    await waitFor(() => {
      expect(tool('Base64 encoder and decoder').checked).toBe(true);
    });
    expect(remembered()).toBe('[]');
    expect(server.seen.find(({ operation }) => operation === `DELETE ${SETTING}`)?.based).toBe(
      '"v2"',
    );
  });

  it('says that the server knows other tools', async () => {
    const opened = await page(problem(404, 'not-found'), (server) => {
      server.on(`PUT ${SETTING}`, wrongFields({ 'disabled/0': 'invalid_value' }));
    });
    await opened.user.click(tool('Base64 encoder and decoder'));
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(alertText()).toMatch(/^The server does not know all of these tools/);
    });
    await opened.user.click(tool('Base64 encoder and decoder'));
    expect(alertText()).toBe('');
  });
});
