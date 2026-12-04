/**
 * The entry to the season layer (SPEC 12, #199). The shell imports only this module; the layer itself
 * (`season-layer.ts`: kern's season code, the decoration, the season button and the art URLs) is a
 * chunk of its own that loads after the first page load, so the shell barely grows.
 */

import type * as Layer from './season-layer.ts';

/** The layer module, as `loadSeasonLayer` resolves it. */
export type SeasonLayer = typeof Layer;

/** Loads the layer. */
export function loadSeasonLayer(): Promise<SeasonLayer> {
  return import('./season-layer.ts');
}
