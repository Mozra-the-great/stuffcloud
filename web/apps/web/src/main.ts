import { mountApp } from './mount-app.ts';
import { registerServiceWorker } from './sw/register.ts';

mountApp('app');
// Offline use (T-25b, ADR 0017): production and end-to-end builds only, never the dev server.
if (import.meta.env.PROD) {
  void registerServiceWorker(window);
}
