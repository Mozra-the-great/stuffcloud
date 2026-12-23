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
  readonly operations: () => string[];
}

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
    operations: () => seen.map((call) => call.operation),
  };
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
