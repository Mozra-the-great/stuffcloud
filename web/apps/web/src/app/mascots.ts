/**
 * Where the mascot art is served from. The component, the cast (names, aliases, pixel grids,
 * motion) and the art itself are kern's (`Mascot`, `MASCOT_SOURCES`, `assets/code/mascots`,
 * ADR 0014, #199): the files are read from the installed package and emitted with the build,
 * so there is one copy of the art and a kern bump carries a change into the app.
 */
import { MASCOT_NAMES, MASCOT_SOURCES, type MascotName } from '@mozra-the-great/kern';
import { KERN_ART_DIR } from './kern-art.ts';

/** Vite resolves the glob at build time; each match is the hashed URL of the emitted file. */
const FILE_URLS: Readonly<Record<string, string>> = import.meta.glob<string>(
  '../../node_modules/@mozra-the-great/kern/assets/code/mascots/*.svg',
  { query: '?url', import: 'default', eager: true },
);

/**
 * The URL of each mascot's emitted SVG file (never inlined: the CSP allows images from the own
 * origin only). Throws when a file is missing.
 */
export function resolveMascotUrls(
  urls: Readonly<Record<string, string>>,
): Readonly<Record<MascotName, string>> {
  const entries = MASCOT_NAMES.map((name): [MascotName, string] => {
    const art = MASCOT_SOURCES[name].art;
    const url = urls[`${KERN_ART_DIR}/${art}.svg`];
    if (url === undefined) {
      throw new Error(`mascot art for ${name} is missing: ${art}.svg`);
    }
    return [name, url];
  });
  return Object.fromEntries(entries) as Record<MascotName, string>;
}

/** Pass as `src` of kern's `Mascot`: `<Mascot name="stuffy" src={MASCOT_URLS.stuffy} />`. */
export const MASCOT_URLS: Readonly<Record<MascotName, string>> = resolveMascotUrls(FILE_URLS);
