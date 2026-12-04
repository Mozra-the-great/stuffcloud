/**
 * Loads a WebAssembly file that is part of the build (ADR 0018). It is the one place of the tools
 * that reads a file over the network, so it is small and narrow: a `GET` of an address on the
 * origin of the page, no credentials, no redirect, no body. A visitor's file never goes through it
 * (the e2e privacy check watches every request of the app).
 */

/** The download of the file went wrong; the message says how, never what was in the file. */
export class AssetError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AssetError';
  }
}

/** The slice of `fetch` that is used; the tests bring their own. */
export type AssetFetch = (
  url: string,
  init: {
    readonly method: 'GET';
    readonly credentials: 'omit';
    readonly redirect: 'error';
    readonly signal?: AbortSignal | undefined;
  },
) => Promise<{
  readonly ok: boolean;
  readonly status: number;
  readonly body: ReadableStream<Uint8Array> | null;
}>;

export interface LoadOptions {
  /** Bytes the file has when it is decoded (what the progress is measured against). */
  readonly expectedBytes: number;
  /** Called after every piece with the bytes read so far (never more than `expectedBytes`). */
  readonly onProgress?: ((loaded: number, total: number) => void) | undefined;
  readonly signal?: AbortSignal | undefined;
  /** The origin of the page; defaults to the one of the global scope. */
  readonly origin?: string | undefined;
  readonly fetcher?: AssetFetch | undefined;
}

/** The slice of the global scope that is read: where the code runs (a page or a worker). */
interface Scope {
  readonly location: { readonly origin: string };
  readonly fetch: AssetFetch;
}

/** `url` as an absolute address on `origin`; throws for any other origin, and for anything that is not a plain http(s) address. */
export function sameOriginUrl(url: string | URL, origin: string): URL {
  let parsed: URL;
  try {
    parsed = new URL(url, origin);
  } catch {
    throw new AssetError('the address is not valid');
  }
  if (parsed.origin !== origin || (parsed.protocol !== 'http:' && parsed.protocol !== 'https:')) {
    throw new AssetError('the file is not on the origin of the app');
  }
  return parsed;
}

function concat(pieces: readonly Uint8Array[], length: number): Uint8Array<ArrayBuffer> {
  const bytes = new Uint8Array(length);
  let offset = 0;
  for (const piece of pieces) {
    bytes.set(piece, offset);
    offset += piece.length;
  }
  return bytes;
}

/**
 * Reads the file at `url` (an address on the own origin) and reports the progress while it comes in.
 * The result has exactly `expectedBytes` bytes: a file that is shorter or longer is not the one
 * the build was made with and is refused.
 */
export async function loadAsset(
  url: string | URL,
  options: LoadOptions,
): Promise<Uint8Array<ArrayBuffer>> {
  const scope = globalThis as unknown as Scope;
  const origin = options.origin ?? scope.location.origin;
  const address = sameOriginUrl(url, origin);
  const fetcher = options.fetcher ?? scope.fetch.bind(scope);
  const response = await fetcher(address.href, {
    method: 'GET',
    credentials: 'omit',
    redirect: 'error',
    signal: options.signal,
  });
  if (!response.ok || response.body === null) {
    throw new AssetError(`the file could not be loaded (status ${String(response.status)})`);
  }
  const reader = response.body.getReader();
  const pieces: Uint8Array[] = [];
  let loaded = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) {
      break;
    }
    loaded += value.length;
    if (loaded > options.expectedBytes) {
      await reader.cancel();
      throw new AssetError('the file is larger than the build says');
    }
    pieces.push(value);
    options.onProgress?.(loaded, options.expectedBytes);
  }
  if (loaded !== options.expectedBytes) {
    throw new AssetError('the file is smaller than the build says');
  }
  return concat(pieces, loaded);
}
