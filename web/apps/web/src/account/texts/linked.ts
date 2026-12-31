import type { components } from '@stuffcloud/api-client';
import { t, type TextsKey } from '../../i18n/pages/texts.ts';
import { isRecord } from '../answers.ts';
import { every, stopOf, type Stop } from '../desk/lists.ts';
import { failureText } from '../failure.ts';
import type { Reply, SessionStore } from '../session.ts';

/**
 * What whoever has the edit link of a text does with it (ADR 0069): reading the text and changing it. No account is needed, and
 * one that is signed in counts for nothing. The secret goes into the header `Authorization` and nowhere else.
 */

/** A file as the form has it. */
export interface DraftFile {
  readonly name: string;
  /** Empty: the name says it. */
  readonly language: string;
  readonly content: string;
}

export interface Draft {
  readonly title: string;
  readonly files: readonly DraftFile[];
}

export interface LinkedText extends Draft {
  readonly address: string;
  /** What a change is based on. */
  readonly etag: string;
}

/** The link opens nothing: the server does not say why. */
export interface Dead {
  readonly kind: 'dead';
}
export type Refused = Dead | Exclude<Stop, { readonly kind: 'signed-out' }>;

const isText = (value: unknown): value is string => typeof value === 'string';

function fileOf({
  name,
  language,
  content,
}: Readonly<Record<string, unknown>>): DraftFile | undefined {
  const chosen = language ?? '';
  return isText(name) && isText(chosen) && isText(content)
    ? { name, language: chosen, content }
    : undefined;
}

export function textOf(data: unknown): LinkedText | undefined {
  if (!isRecord(data) || !isRecord(data['meta'])) {
    return undefined;
  }
  const { title } = data;
  const { address, etag } = data['meta'];
  const files = every(data['files'], fileOf);
  return isText(title) && isText(address) && isText(etag) && files !== undefined
    ? { title, files, address, etag }
    : undefined;
}

export function refusedOf(reply: Reply | undefined): Refused {
  const stop = stopOf(reply);
  // Nobody is signed in with a link: the server refuses the link itself.
  return stop.kind === 'signed-out' ? { kind: 'dead' } : stop;
}

const authorization = (secret: string) => ({ Authorization: `EditLink ${secret}` }) as const;

export async function readText(
  session: SessionStore,
  secret: string,
): Promise<{ readonly kind: 'read'; readonly text: LinkedText } | Refused> {
  const reply = await session.ask((client) =>
    client.GET('/api/v1/edit-link/text', { params: { header: authorization(secret) } }),
  );
  const text = textOf(reply?.data);
  return text === undefined ? refusedOf(reply) : { kind: 'read', text };
}

export function bodyOf({ title, files }: Draft): components['schemas']['LinkedTextSpec'] {
  return {
    title,
    files: files.map(({ name, language, content }) => ({
      name,
      language: language.trim() === '' ? null : language.trim(),
      content,
    })),
  };
}

const isRead = (answer: {
  readonly kind: string;
}): answer is { readonly kind: 'read'; readonly text: LinkedText } => answer.kind === 'read';

/** Whether the server has just this text. It drops the spaces around a title. */
function isSame(one: Draft, other: Draft): boolean {
  const plain = (draft: Draft): string =>
    JSON.stringify(bodyOf({ ...draft, title: draft.title.trim() }));
  return plain(one) === plain(other);
}

export interface Saved {
  readonly kind: 'saved';
  readonly etag: string;
}

/**
 * Stores the text in place of the version `etag`; one that somebody else has changed since stays (`changed`). Without an answer
 * the server is asked what it has now, so nobody saves twice or is told of a stranger who is themselves.
 */
export async function saveText(
  session: SessionStore,
  secret: string,
  etag: string,
  draft: Draft,
): Promise<Saved | Refused> {
  const reply = await session.writeAsAnybody((client, token) =>
    client.PUT('/api/v1/edit-link/text', {
      params: {
        header: { ...authorization(secret), 'If-Match': etag, 'X-CSRF-Token': token },
      },
      body: bodyOf(draft),
    }),
  );
  const data: unknown = reply?.data;
  if (isRecord(data) && isText(data['etag'])) {
    return { kind: 'saved', etag: data['etag'] };
  }
  return savedOf(refusedOf(reply), draft, etag, () => readText(session, secret));
}

/** Looks what became of a write without an answer; `read` asks for the text as it is now. Every other refusal stays one. */
export async function savedOf<Reason extends { readonly kind: string }>(
  refused: Reason,
  draft: Draft,
  etag: string | undefined,
  read: () => Promise<{ readonly kind: 'read'; readonly text: LinkedText } | Reason>,
): Promise<Saved | Reason | { readonly kind: 'changed' }> {
  if (refused.kind !== 'unreachable') {
    return refused;
  }
  const now = await read();
  if (!isRead(now)) {
    return refused;
  }
  if (isSame(now.text, draft)) {
    return { kind: 'saved', etag: now.text.etag };
  }
  return now.text.etag === etag ? refused : { kind: 'changed' };
}

const FIELD = /^files\/\d+\/(name|language|content)$/;

/**
 * The texts for the fields that the server names, by the names of the fields of the form: `title`, `files` for all of them
 * together, and `files/0/name` and so on. What it names besides has no field, and no text.
 */
export function fieldTexts(
  fields: ReadonlyMap<string, string>,
): Readonly<Record<string, TextsKey | undefined>> {
  const texts: Record<string, TextsKey> = {};
  for (const [field, code] of fields) {
    const part = FIELD.exec(field)?.[1];
    if (field === 'title') {
      texts[field] = 'edit.titleWrong';
    } else if (field === 'files') {
      texts[field] = 'edit.filesWrong';
    } else if (part === 'name') {
      texts[field] = code === 'duplicate' ? 'edit.nameTwice' : 'edit.nameWrong';
    } else if (part === 'language') {
      texts[field] = 'edit.languageWrong';
    } else if (part === 'content') {
      texts[field] = 'edit.contentWrong';
    }
  }
  return texts;
}

/** The field to go on in: the first one with a text, in the order of the form. */
export function firstField(
  texts: Readonly<Record<string, TextsKey | undefined>>,
  draft: Draft,
): string | undefined {
  const order = [
    'title',
    ...draft.files.flatMap((_file, index) =>
      ['name', 'language', 'content'].map((part) => `files/${String(index)}/${part}`),
    ),
  ];
  return order.find((field) => texts[field] !== undefined);
}

/** Why the text was not saved, and what to do about it. What the form can say at a field is not here. */
export function notSavedText(reason: Exclude<Refused, { readonly kind: 'fields' }>): string {
  switch (reason.kind) {
    case 'changed':
      return t('edit.changed');
    case 'dead':
    case 'gone':
      return t('edit.deadNow');
    case 'limit':
      return t('edit.noRoom');
    case 'forbidden':
      return t('edit.notNow');
    case 'conflict':
      return t('edit.busy');
    case 'step-up-needed':
      return failureText({ kind: 'refused' });
    case 'wait':
    case 'locked':
    case 'app-unavailable':
    case 'unreachable':
    case 'refused':
      return failureText(reason);
  }
}
