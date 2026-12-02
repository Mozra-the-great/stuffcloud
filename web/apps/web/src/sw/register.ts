// Registers the offline worker (T-25b, #190, ADR 0017) once the page has loaded, so it never
// competes with the first load. Only the production and end-to-end builds call it (`main.ts`).
// No import from `policy.ts`: a module shared with the worker would become a chunk both import,
// and `/sw.js` must stay one classic script (a unit test keeps the path equal to `policy.ts`).

/** Where the worker is served; equal to `SERVICE_WORKER_PATH` of `policy.ts`. */
export const WORKER_URL = '/sw.js';

/** What the registration needs of the window. */
export interface RegistrationHost {
  readonly navigator: { readonly serviceWorker?: Pick<ServiceWorkerContainer, 'register'> };
  readonly document: Pick<Document, 'readyState'>;
  addEventListener(type: 'load', listener: () => void, options: { once: true }): void;
}

async function register(container: Pick<ServiceWorkerContainer, 'register'>): Promise<void> {
  try {
    // `updateViaCache: 'none'`: every update check asks the server for `/sw.js`, whatever the
    // HTTP cache holds.
    await container.register(WORKER_URL, { scope: '/', updateViaCache: 'none' });
  } catch {
    // Offline use is optional (SPEC 7): without the worker the app works online, as before.
  }
}

/**
 * Registers `/sw.js` for the whole origin after `load` (at once when the page has loaded already).
 * A browser without service workers, or one that refuses the registration (private mode, storage
 * switched off), keeps the app working online, so a failure is ignored. Resolves once the
 * registration has been attempted.
 */
export function registerServiceWorker(host: RegistrationHost): Promise<void> {
  const container = host.navigator.serviceWorker;
  if (container === undefined) {
    return Promise.resolve();
  }
  if (host.document.readyState === 'complete') {
    return register(container);
  }
  return new Promise((done) => {
    host.addEventListener(
      'load',
      () => {
        void register(container).then(done);
      },
      { once: true },
    );
  });
}
