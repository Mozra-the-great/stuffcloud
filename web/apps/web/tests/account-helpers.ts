/** A server for the unit tests of the account pages: it answers what the test says, in order. */

export const ORIGIN = 'https://stuff.example';

/** CSRF tokens that can be told apart. */
export const TOKENS = {
  first: '1'.repeat(64),
  second: '2'.repeat(64),
  third: '3'.repeat(64),
} as const;

export const PASSWORD = 'correct horse battery';

export interface Seen {
  readonly operation: string;
  readonly url: string;
  readonly token: string | null;
  readonly body: string;
  /** The version a write is based on: `If-Match`, or `new` for `If-None-Match: *`. */
  readonly based: string | undefined;
  /** The header `Authorization`: only a page of a link sends one. */
  readonly authorization: string | undefined;
}

export function json(
  body: unknown,
  status = 200,
  headers: Readonly<Record<string, string>> = {},
): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      'content-type': status < 400 ? 'application/json' : 'application/problem+json',
      ...headers,
    },
  });
}

export function problem(
  status: number,
  marker: string,
  headers: Readonly<Record<string, string>> = {},
  detail = '',
): Response {
  return json(
    { type: `https://docs.example/problems.md#${marker}`, title: marker, status, detail },
    status,
    headers,
  );
}

export function signedOut(token: string = TOKENS.first): Response {
  return json({ authenticated: false, csrf_token: token });
}

export function signedIn(
  token: string = TOKENS.second,
  more: Readonly<Record<string, unknown>> = {},
): Response {
  return json({
    authenticated: true,
    csrf_token: token,
    user: { login: 'alice', role: 'user', kind: 'person' },
    session: {
      created_at: '2026-12-22T09:30:00Z',
      idle_expires_at: '2026-12-29T09:30:00Z',
      absolute_expires_at: '2027-01-21T09:30:00Z',
    },
    ...more,
  });
}

export function challenged(methods: readonly string[] = ['totp', 'recovery_code']): Response {
  return json(
    {
      second_factor_required: true,
      challenge: 'c'.repeat(64),
      expires_at: '2026-12-22T12:05:00Z',
      methods,
    },
    202,
  );
}

type Step = Response | Promise<Response> | 'lost';

export interface FakeServer {
  readonly fetch: typeof fetch;
  readonly seen: Seen[];
  /** Adds answers for `operation` (`GET /auth/session`), taken in order; the last one stays. */
  readonly on: (operation: string, ...steps: readonly Step[]) => void;
  /** The calls so far, without what the pages only read to show it (see `seen` for those). */
  readonly operations: () => string[];
}

/** Read by the pages to show it; no test of a write is about them. */
const SHOWN: ReadonlySet<string> = new Set([
  'GET /settings/signup',
  'GET /features',
  'GET /anonymous-hosting',
  'GET /account',
  'GET /account/second-factor',
  'GET /account/passkeys',
  'GET /account/identities',
  'GET /account/sign-in-changes',
  'GET /account/limits',
]);

export function fakeServer(): FakeServer {
  const steps = new Map<string, Step[]>();
  const seen: Seen[] = [];
  const answer = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const request = new Request(input, init);
    const url = new URL(request.url);
    const operation = `${request.method} ${url.pathname.replace('/api/v1', '')}`;
    seen.push({
      operation,
      url: request.url,
      token: request.headers.get('x-csrf-token'),
      body: await request.text(),
      based:
        request.headers.get('if-match') ??
        (request.headers.get('if-none-match') === '*' ? 'new' : undefined),
      authorization: request.headers.get('authorization') ?? undefined,
    });
    const queue = steps.get(operation);
    const step = queue !== undefined && queue.length > 1 ? queue.shift() : queue?.[0];
    if (step === undefined) {
      throw new Error(`no answer for ${operation}`);
    }
    if (step === 'lost') {
      throw new TypeError('connection lost');
    }
    return (await step).clone();
  };
  return {
    fetch: answer,
    seen,
    on: (operation, ...added) => {
      steps.set(operation, [...added]);
    },
    operations: () => seen.map((call) => call.operation).filter((name) => !SHOWN.has(name)),
  };
}

/** A `422` that names these fields. */
export function wrongFields(fields: Readonly<Record<string, string>>): Response {
  return json(
    {
      type: 'https://docs.example/problems.md#validation-failed',
      title: 'Validation failed',
      status: 422,
      errors: Object.entries(fields).map(([name, code]) => ({
        pointer: `/${name}`,
        code,
        detail: 'an English sentence',
      })),
    },
    422,
  );
}

/** The profile of alice. */
export function profile(more: Readonly<Record<string, unknown>> = {}): Response {
  return json({
    login: 'alice',
    email: 'alice@example.com',
    role: 'user',
    kind: 'person',
    created_at: '2026-01-05T12:00:00Z',
    has_password: true,
    ...more,
  });
}

/** The state of the second factor. */
export function factor(
  totp: 'off' | 'pending' | 'active',
  more: Readonly<Record<string, unknown>> = {},
): Response {
  return json({
    totp,
    recovery_codes_remaining: totp === 'active' ? 10 : 0,
    failed_attempts: 0,
    enabled_at: totp === 'active' ? '2026-12-20T12:00:00Z' : null,
    ...more,
  });
}

/** A response that arrives when the test says so. */
export function later(): {
  readonly answer: Promise<Response>;
  readonly send: (r: Response) => void;
} {
  let send: (response: Response) => void = () => undefined;
  const answer = new Promise<Response>((resolve) => {
    send = resolve;
  });
  return { answer, send };
}

/** A settings group as `GET` answers it. */
export function group(value: object, etag = '"v1"', updated = '2026-12-20T08:00:00Z'): Response {
  return json(withMeta(value, etag, updated));
}

function withMeta(value: object, etag: string, updated: string): object {
  return { ...value, meta: { id: 'x', etag, created_at: updated, updated_at: updated } };
}

/** The answer to a write of a settings group. */
export function written(
  result: 'created' | 'updated' | 'unchanged' | 'deleted',
  value?: object,
  etag = '"v2"',
): Response {
  return json({
    result,
    dry_run: false,
    diff: [],
    ...(value === undefined ? {} : { resource: withMeta(value, etag, '2026-12-21T08:00:00Z') }),
  });
}
