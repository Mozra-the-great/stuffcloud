import { screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
  legal,
  LEGAL_FIELDS,
  LEGAL_LABELS,
  MAX_ADDITIONS,
  MAX_IMPRINT,
  missingFields,
} from '../src/admin/legal.ts';
import type { FieldErrors } from '../src/admin/groups.ts';
import { i18n } from '../src/i18n/index.ts';
import type { Legal } from '../src/legal/legal.ts';
import {
  group,
  problem,
  profile,
  signedIn,
  wrongFields,
  written,
  type FakeServer,
} from './account-helpers.ts';
import { open, press, type Opened } from './account-page.ts';

const EMPTY: Legal = {
  imprint: '',
  abuse_email: '',
  privacy_additions_en: '',
  privacy_additions_de: '',
};
const FULL: Legal = {
  imprint: 'Example Operator',
  abuse_email: 'abuse@example.com',
  privacy_additions_en: 'english',
  privacy_additions_de: 'deutsch',
};
const SETTING = '/settings/legal';
const TOO_LONG = (max: string): string =>
  `Not possible: at most ${max} characters, and no tabs or invisible characters.`;

const said = (errors: FieldErrors): Record<string, string | undefined> =>
  Object.fromEntries(Object.entries(errors).map(([name, text]) => [name, text?.()]));

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  i18n.setLocale('en');
});

describe('the group legal', () => {
  it('is empty by default and takes what the server answers', () => {
    expect(legal.defaults).toEqual(EMPTY);
    expect(legal.toDraft(undefined)).toEqual(EMPTY);
    expect(legal.toDraft(FULL)).toEqual(FULL);
    expect(legal.toDraft(FULL)).not.toBe(FULL);
    expect(legal.api.parse({ ...FULL, meta: {} })).toEqual(FULL);
    expect(legal.api.parse({ imprint: '' })).toBeUndefined();
  });

  it('sends the texts without the white space around them', () => {
    expect(
      legal.toValue({
        imprint: ' a\nb \n',
        abuse_email: ' x@example.com ',
        privacy_additions_en: '\n',
        privacy_additions_de: '\tc',
      }),
    ).toEqual({
      imprint: 'a\nb',
      abuse_email: 'x@example.com',
      privacy_additions_en: '',
      privacy_additions_de: 'c',
    });
  });

  it('checks the lengths in characters and that the address is one', () => {
    expect(legal.check(EMPTY)).toEqual({});
    expect(legal.check(FULL)).toEqual({});
    const at: Legal = {
      imprint: '\u{1f600}'.repeat(MAX_IMPRINT),
      abuse_email: '',
      privacy_additions_en: 'a'.repeat(MAX_ADDITIONS),
      privacy_additions_de: 'a'.repeat(MAX_ADDITIONS),
    };
    expect(legal.check(at)).toEqual({});
    expect(
      said(
        legal.check({
          imprint: `${at.imprint}a`,
          abuse_email: 'nobody',
          privacy_additions_en: `${at.privacy_additions_en}a`,
          privacy_additions_de: `${at.privacy_additions_de}a`,
        }),
      ),
    ).toEqual({
      imprint: TOO_LONG('4,000'),
      abuse_email: 'Enter one e-mail address, or leave the field empty.',
      privacy_additions_en: TOO_LONG('10,000'),
      privacy_additions_de: TOO_LONG('10,000'),
    });
  });

  it('has a text for every field the server refuses', () => {
    expect(Object.keys(legal.invalid)).toEqual([...LEGAL_FIELDS]);
    expect(legal.invalid['imprint']?.([])).toBe(TOO_LONG('4,000'));
    expect(legal.invalid['privacy_additions_de']?.([])).toBe(TOO_LONG('10,000'));
  });

  it('says what is missing', () => {
    expect(missingFields(undefined)).toEqual([...LEGAL_FIELDS]);
    expect(missingFields(FULL)).toEqual([]);
    expect(missingFields({ ...FULL, abuse_email: '' })).toEqual(['abuse_email']);
    expect(legal.describe(undefined).map(({ text }) => text)).toEqual(
      LEGAL_FIELDS.map(() => 'Not given'),
    );
    expect(legal.describe(FULL)).toEqual(
      LEGAL_FIELDS.map((field) => ({ label: LEGAL_LABELS[field], text: FULL[field] })),
    );
  });
});

describe('the page', () => {
  const admin = (prepare: (server: FakeServer) => void): Opened =>
    open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        prepare(server);
      },
      '',
      'legal',
    );
  const listed = (): string[] =>
    [...document.querySelectorAll('main li')].map((one) => one.textContent.trim());

  it('lists what is missing until it is saved, and links to both pages', async () => {
    const saved = { ...EMPTY, imprint: 'Example\nOperator', abuse_email: 'abuse@example.com' };
    const { user, server } = admin((fake) => {
      fake.on(`GET ${SETTING}`, problem(404, 'not-found'));
      fake.on(`PUT ${SETTING}`, written('created', saved), written('updated', FULL));
    });
    await screen.findByRole('heading', { name: 'Still missing' });
    expect(listed()).toEqual([
      'Who runs this server',
      'Address for reports of misuse',
      'Additions to the privacy page, English',
      'Additions to the privacy page, German',
    ]);
    expect(screen.getByRole('link', { name: 'Open the imprint' }).getAttribute('href')).toBe(
      '/imprint',
    );
    expect(screen.getByRole('link', { name: 'Open the privacy page' }).getAttribute('href')).toBe(
      '/privacy',
    );
    await user.type(
      screen.getByRole('textbox', { name: 'Who runs this server' }),
      'Example{Enter}Operator',
    );
    await user.type(
      screen.getByRole('textbox', { name: 'Address for reports of misuse' }),
      'abuse@example.com',
    );
    await press(user, 'Save');
    await waitFor(() => {
      expect(listed()).toHaveLength(2);
    });
    expect(JSON.parse(String(server.seen.at(-1)?.body))).toEqual(saved);
    await press(user, 'Save');
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: 'Still missing' })).toBeNull();
    });
  });

  it('deletes the texts with a reset', async () => {
    const { user, server } = admin((fake) => {
      fake.on(`GET ${SETTING}`, group(FULL));
      fake.on(`DELETE ${SETTING}`, written('deleted'));
    });
    await screen.findByRole('textbox', { name: 'Who runs this server' });
    expect(listed()).toEqual([]);
    await press(user, 'Reset to the default');
    await screen.findByText(/^Then your texts are deleted/);
    await press(user, 'Reset');
    await waitFor(() => {
      expect(listed()).toHaveLength(4);
    });
    expect(server.seen.at(-1)).toMatchObject({ operation: `DELETE ${SETTING}`, based: '"v1"' });
  });

  it('shows at the field what the server does not take, until it is edited', async () => {
    const { user } = admin((fake) => {
      fake.on(`GET ${SETTING}`, group(FULL));
      fake.on(
        `PUT ${SETTING}`,
        wrongFields(Object.fromEntries(LEGAL_FIELDS.map((f) => [f, 'invalid_value']))),
      );
    });
    await screen.findByRole('textbox', { name: 'Who runs this server' });
    await press(user, 'Save');
    const wrong = (): number => document.querySelectorAll('[aria-invalid="true"]').length;
    await waitFor(() => {
      expect(wrong()).toBe(4);
    });
    for (const [index, box] of screen.getAllByRole('textbox').entries()) {
      await user.type(box, 'x');
      expect(wrong()).toBe(3 - index);
    }
  });
});
