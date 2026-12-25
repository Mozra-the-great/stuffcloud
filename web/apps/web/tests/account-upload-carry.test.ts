import { afterEach, describe, expect, it, vi } from 'vitest';
import { carrying } from '../src/account/upload/carry.ts';
import { fakeServer, json, ORIGIN, type FakeServer } from './account-helpers.ts';
import { carryTo } from './upload-helpers.ts';

// The way of a large body to the server (#52): the answer as `fetch` would give it, and nothing left behind.

const SEND = 'POST /sites/example.org/garden/archive';
const request = (): Request =>
  new Request(`${ORIGIN}/api/v1/sites/example.org/garden/archive`, { method: 'POST' });

function serverWith(answer: Response | 'lost'): FakeServer {
  const server = fakeServer();
  server.on(SEND, answer);
  return server;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('carrying a body', () => {
  it('has only the headers that the server sent', async () => {
    const server = serverWith(json({ a: 1 }, 201));
    carryTo(() => server);
    const send = carrying(new Blob(['x']), () => undefined, new AbortController().signal);
    const response = await send(request());
    expect(response.status).toBe(201);
    expect(response.headers.get('content-type')).toContain('json');
    expect(response.headers.has('retry-after')).toBe(false);
    await expect(response.json()).resolves.toEqual({ a: 1 });
  });

  it('says that the connection ended, as an error of the network', async () => {
    const server = serverWith('lost');
    carryTo(() => server);
    const send = carrying(new Blob(['x']), () => undefined, new AbortController().signal);
    await expect(send(request())).rejects.toThrow(new TypeError('the connection ended'));
  });

  it('does not listen to the signal any more when the answer is there', async () => {
    const server = serverWith(json({}));
    const carried = carryTo(() => server);
    const abort = new AbortController();
    await carrying(new Blob(['x']), () => undefined, abort.signal)(request());
    abort.abort();
    expect(carried.map(({ aborted }) => aborted())).toEqual([false]);
  });
});
