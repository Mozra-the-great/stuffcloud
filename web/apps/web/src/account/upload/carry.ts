/**
 * Brings a request with a large body to the server and says how much of it has gone (#52). `fetch` cannot say that, and
 * a body as a stream, which could be counted, has no length: the server wants to know it before it takes anything.
 *
 * The request is one of the generated client, with its headers. Only the way it is sent is another one.
 */
export function carrying(
  body: Blob,
  sent: (bytes: number) => void,
  signal: AbortSignal,
): (request: Request) => Promise<Response> {
  return async (request) => {
    signal.throwIfAborted();
    const xhr = new XMLHttpRequest();
    const stop = (): void => {
      xhr.abort();
    };
    signal.addEventListener('abort', stop);
    try {
      await new Promise<void>((resolve, reject) => {
        const lost = (): void => {
          reject(new TypeError('the connection ended'));
        };
        xhr.addEventListener('load', () => {
          resolve();
        });
        xhr.addEventListener('error', lost);
        xhr.addEventListener('abort', lost);
        xhr.upload.addEventListener('progress', ({ loaded }) => {
          sent(loaded);
        });
        xhr.open(request.method, request.url);
        request.headers.forEach((value, name) => {
          xhr.setRequestHeader(name, value);
        });
        xhr.send(body);
      });
    } finally {
      signal.removeEventListener('abort', stop);
    }
    const headers = new Headers();
    for (const name of ['content-type', 'retry-after']) {
      const value = xhr.getResponseHeader(name);
      if (value !== null) {
        headers.set(name, value);
      }
    }
    return new Response(xhr.responseText, { status: xhr.status, headers });
  };
}
