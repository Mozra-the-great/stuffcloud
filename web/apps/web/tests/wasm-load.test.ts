import { describe, expect, it, vi } from 'vitest';
import { AssetError, loadAsset, sameOriginUrl, type AssetFetch } from '../src/wasm/load.ts';

const ORIGIN = 'https://tools.example';

function streamOf(pieces: readonly number[][]): ReadableStream<Uint8Array> {
  let next = 0;
  return new ReadableStream<Uint8Array>({
    pull(controller) {
      const piece = pieces[next];
      next += 1;
      if (piece === undefined) {
        controller.close();
      } else {
        controller.enqueue(Uint8Array.from(piece));
      }
    },
  });
}

function answering(
  pieces: readonly number[][],
  response: { ok?: boolean; status?: number; body?: null } = {},
): { fetcher: AssetFetch; calls: { url: string; init: Parameters<AssetFetch>[1] }[] } {
  const calls: { url: string; init: Parameters<AssetFetch>[1] }[] = [];
  return {
    calls,
    fetcher: (url, init) => {
      calls.push({ url, init });
      return Promise.resolve({
        ok: response.ok ?? true,
        status: response.status ?? 200,
        body: response.body === null ? null : streamOf(pieces),
      });
    },
  };
}

describe('sameOriginUrl', () => {
  it('accepts an address on the origin, absolute or relative', () => {
    expect(sameOriginUrl('/assets/x.wasm', ORIGIN).href).toBe(`${ORIGIN}/assets/x.wasm`);
    expect(sameOriginUrl(`${ORIGIN}/assets/x.wasm`, ORIGIN).href).toBe(`${ORIGIN}/assets/x.wasm`);
    expect(sameOriginUrl(new URL('/assets/y.wasm', ORIGIN), ORIGIN).pathname).toBe(
      '/assets/y.wasm',
    );
    expect(sameOriginUrl('http://localhost:8080/a', 'http://localhost:8080').pathname).toBe('/a');
  });

  it('refuses another origin, another port, another scheme and other kinds of address', () => {
    for (const url of [
      'https://other.example/assets/x.wasm',
      'https://tools.example:8443/assets/x.wasm',
      'http://tools.example/assets/x.wasm',
      '//other.example/x',
      'data:application/wasm;base64,AA==',
      'blob:https://tools.example/1234',
      'file:///etc/passwd',
      'javascript:alert(1)',
    ]) {
      expect(() => sameOriginUrl(url, ORIGIN), url).toThrow(AssetError);
    }
  });

  it('says so when the address is not an address', () => {
    expect(() => sameOriginUrl('http://', ORIGIN)).toThrow('the address is not valid');
    expect(() => sameOriginUrl('https://other.example/x', ORIGIN)).toThrow(
      'the file is not on the origin of the app',
    );
  });
});

describe('loadAsset', () => {
  it('reads the file piece by piece, reports each piece and returns exactly the bytes', async () => {
    const { fetcher, calls } = answering([[1, 2], [3], [4, 5]]);
    const progress = vi.fn();
    const bytes = await loadAsset('/assets/x.wasm', {
      expectedBytes: 5,
      onProgress: progress,
      origin: ORIGIN,
      fetcher,
    });
    expect(Array.from(bytes)).toEqual([1, 2, 3, 4, 5]);
    expect(progress.mock.calls).toEqual([
      [2, 5],
      [3, 5],
      [5, 5],
    ]);
    expect(calls).toHaveLength(1);
  });

  it('asks with a plain GET: no credentials, no redirect, no body, the signal of the caller', async () => {
    const { fetcher, calls } = answering([[1]]);
    const controller = new AbortController();
    await loadAsset('/assets/x.wasm', {
      expectedBytes: 1,
      origin: ORIGIN,
      fetcher,
      signal: controller.signal,
    });
    expect(calls[0]).toEqual({
      url: `${ORIGIN}/assets/x.wasm`,
      init: {
        method: 'GET',
        credentials: 'omit',
        redirect: 'error',
        signal: controller.signal,
      },
    });
  });

  it('never calls the network for an address off the origin', async () => {
    const fetcher = vi.fn<AssetFetch>();
    await expect(
      loadAsset('https://other.example/x.wasm', { expectedBytes: 1, origin: ORIGIN, fetcher }),
    ).rejects.toThrow(AssetError);
    expect(fetcher).not.toHaveBeenCalled();
  });

  it('refuses an answer that is not a success or has no body, and names the status', async () => {
    await expect(
      loadAsset('/x', {
        expectedBytes: 1,
        origin: ORIGIN,
        fetcher: answering([], { ok: false, status: 404 }).fetcher,
      }),
    ).rejects.toThrow('the file could not be loaded (status 404)');
    await expect(
      loadAsset('/x', {
        expectedBytes: 1,
        origin: ORIGIN,
        fetcher: answering([], { body: null }).fetcher,
      }),
    ).rejects.toThrow('the file could not be loaded (status 200)');
  });

  it('refuses a file that is larger than the build says, and stops reading', async () => {
    const cancel = vi.fn();
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        controller.enqueue(new Uint8Array(3));
      },
      cancel,
    });
    await expect(
      loadAsset('/x', {
        expectedBytes: 5,
        origin: ORIGIN,
        fetcher: () => Promise.resolve({ ok: true, status: 200, body: stream }),
      }),
    ).rejects.toThrow('the file is larger than the build says');
    expect(cancel).toHaveBeenCalledTimes(1);
  });

  it('takes a file of exactly the size and refuses one that is a byte short or over', async () => {
    await expect(
      loadAsset('/x', {
        expectedBytes: 3,
        origin: ORIGIN,
        fetcher: answering([[1, 2, 3]]).fetcher,
      }),
    ).resolves.toHaveLength(3);
    await expect(
      loadAsset('/x', { expectedBytes: 3, origin: ORIGIN, fetcher: answering([[1, 2]]).fetcher }),
    ).rejects.toThrow('the file is smaller than the build says');
    await expect(
      loadAsset('/x', {
        expectedBytes: 3,
        origin: ORIGIN,
        fetcher: answering([
          [1, 2],
          [3, 4],
        ]).fetcher,
      }),
    ).rejects.toThrow('the file is larger than the build says');
  });

  it('works without a progress callback', async () => {
    const bytes = await loadAsset('/x', {
      expectedBytes: 1,
      origin: ORIGIN,
      fetcher: answering([[9]]).fetcher,
    });
    expect(Array.from(bytes)).toEqual([9]);
  });

  it('uses the origin and the fetch of the global scope when none is given', async () => {
    const original = globalThis.fetch;
    const fetched: string[] = [];
    vi.stubGlobal('fetch', (url: string) => {
      fetched.push(url);
      return Promise.resolve({ ok: true, status: 200, body: streamOf([[7]]) });
    });
    try {
      const bytes = await loadAsset('/assets/z.wasm', { expectedBytes: 1 });
      expect(Array.from(bytes)).toEqual([7]);
      expect(fetched).toEqual([`${window.location.origin}/assets/z.wasm`]);
    } finally {
      vi.stubGlobal('fetch', original);
      vi.unstubAllGlobals();
    }
  });

  it('names its error', () => {
    expect(new AssetError('x').name).toBe('AssetError');
  });
});
