import toolsConfig from '../../tools.config.json';
import { buildRegistry, type ManifestModules } from './registry.ts';

/**
 * Every `src/tools/<id>/manifest.ts` (eager: the manifests are small data, the tools themselves
 * load lazily through `load()`). Adding a tool is adding that directory; nothing else lists it.
 */
const MANIFESTS: ManifestModules = import.meta.glob<{ default?: unknown }>(
  '../tools/*/manifest.ts',
  { eager: true },
);

/**
 * The tools this build ships, built from the manifests and `tools.config.json`: navigation,
 * search and routes all read this list. A broken manifest throws here, so the app does not start
 * (and `vite build` already failed on it, see `scripts/check-tools.ts`).
 */
const REGISTRY = buildRegistry(MANIFESTS, { config: toolsConfig });
export const TOOL_ENTRIES = REGISTRY.entries;

/** The ids `tools.config.json` leaves out of this build; an admin cannot switch them on (ADR 0038). */
export const LEFT_OUT = REGISTRY.disabled;
