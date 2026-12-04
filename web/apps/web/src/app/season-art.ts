/**
 * Where the season art is served (SPEC 12, #199). The sets, their rules and their art are kern's
 * (`setSeason`, `SeasonDecor`, `assets/code/seasonal`): the files are read from the installed package
 * and emitted with the build like the mascots (`mascots.ts`), so a kern bump carries new art into the
 * app. Only the lazy season layer imports this module, so the URLs stay out of the first page load.
 */
import type { SeasonArtSource } from '@mozra-the-great/kern';
import { KERN_ART_DIR } from './kern-art.ts';

/** Vite resolves the globs at build time; each match is the hashed URL of the emitted file. */
const FILE_URLS: Readonly<Record<string, string>> = import.meta.glob<string>(
  [
    '../../node_modules/@mozra-the-great/kern/assets/code/seasonal/*.svg',
    '../../node_modules/@mozra-the-great/kern/assets/code/mascots/*.svg',
  ],
  { query: '?url', import: 'default', eager: true },
);

/**
 * kern's `base` for `setSeason`: the URL of one piece of art from its path under `assets/code/`
 * without `.svg` (`seasonal/deco-snow`). A path without an emitted file gives `undefined`, and kern
 * leaves that piece out (never a URL the app does not serve).
 */
export function seasonArtSource(urls: Readonly<Record<string, string>>): SeasonArtSource {
  return (path: string): string | undefined => urls[`${KERN_ART_DIR}/${path}.svg`];
}

/** The source the app passes to `setSeason`. */
export const SEASON_ART: SeasonArtSource = seasonArtSource(FILE_URLS);
