import type { OfflineManifest } from './policy.ts';
import { serveOffline, type WorkerScope } from './worker.ts';

// Entry of the service worker, emitted as `/sw.js` by `scripts/service-worker.ts` (ADR 0017).
// The plugin replaces the identifier below with the manifest of the build (its id and the shell).
declare const __STUFFCLOUD_OFFLINE_MANIFEST__: OfflineManifest;

serveOffline(self as unknown as WorkerScope, __STUFFCLOUD_OFFLINE_MANIFEST__);
