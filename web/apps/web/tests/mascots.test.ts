import { render } from '@testing-library/svelte';
import { Mascot, MASCOT_NAMES, MASCOT_SOURCES } from '@mozra-the-great/kern';
import { describe, expect, it } from 'vitest';
import { KERN_ART_DIR } from '../src/app/kern-art.ts';
import { MASCOT_URLS, resolveMascotUrls } from '../src/app/mascots.ts';
import { readAppFile, readKernFile } from './helpers.ts';

// kern owns the component, the cast, the motion and the art (its tests: kern docs/testing.md, rows
// `mascot` and `mascots`; ADR 0014, #199). These tests keep the app's use of them in step.

describe('mascot catalogue', () => {
  it('lists nine mascots, each once, with unique source files', () => {
    expect(MASCOT_NAMES).toHaveLength(9);
    expect(new Set(MASCOT_NAMES).size).toBe(9);
    const files = MASCOT_NAMES.map((name) => MASCOT_SOURCES[name].file);
    expect(new Set(files).size).toBe(9);
  });

  it('names the animal of each mascot', () => {
    const animals: Record<string, string> = {
      stuffy: 'axolotl',
      mochi: 'cat',
      hop: 'frog',
      bun: 'bunny',
      bloop: 'jellyfish',
      waddle: 'penguin',
      ember: 'fox',
      boo: 'ghost',
      cumulo: 'cloud',
    };
    for (const name of MASCOT_NAMES) {
      expect(MASCOT_SOURCES[name].animal, name).toBe(animals[name]);
    }
  });

  it.each(MASCOT_NAMES)("%s: kern's pixel grid equals the viewBox of its SVG", (name) => {
    const source = MASCOT_SOURCES[name];
    const svg = readKernFile(`assets/code/${source.art}.svg`);
    expect(svg).toContain(`viewBox="0 0 ${String(source.cols)} ${String(source.rows)}"`);
    expect(svg).toContain('shape-rendering="crispEdges"');
  });

  it('resolves every mascot to an emitted SVG file url', () => {
    for (const name of MASCOT_NAMES) {
      expect(MASCOT_URLS[name], `${name} has no svg url`).toMatch(/\.svg$/);
    }
    expect(new Set(MASCOT_NAMES.map((name) => MASCOT_URLS[name])).size).toBe(9);
  });

  it('reads the glob from the folder KERN_ART_DIR names', () => {
    expect(readAppFile('src/app/mascots.ts')).toContain(`'${KERN_ART_DIR}/mascots/*.svg'`);
  });

  it('throws naming the mascot and file when an svg is missing', () => {
    const urls: Record<string, string> = {};
    for (const name of MASCOT_NAMES) {
      urls[`${KERN_ART_DIR}/${MASCOT_SOURCES[name].art}.svg`] = `/${name}.svg`;
    }
    expect(resolveMascotUrls(urls).stuffy).toBe('/stuffy.svg');
    const ghostKey = `${KERN_ART_DIR}/mascots/mascot-ghost.svg`;
    const withoutGhost = Object.fromEntries(
      Object.entries(urls).filter(([key]) => key !== ghostKey),
    );
    expect(Object.keys(withoutGhost)).toHaveLength(8);
    expect(() => resolveMascotUrls(withoutGhost)).toThrow(
      'mascot art for boo is missing: mascots/mascot-ghost.svg',
    );
  });
});

describe('kern Mascot with its art', () => {
  it.each(MASCOT_NAMES)('%s draws the kern file at a whole scale, decoratively', (name) => {
    const { container } = render(Mascot, { name, src: MASCOT_URLS[name], scale: 6 });
    const image = container.querySelector('img');
    expect(image?.getAttribute('src')).toBe(MASCOT_URLS[name]);
    expect(image?.getAttribute('width')).toBe(String(MASCOT_SOURCES[name].cols * 6));
    expect(image?.getAttribute('height')).toBe(String(MASCOT_SOURCES[name].rows * 6));
    expect(image?.getAttribute('alt')).toBe('');
    expect(image?.getAttribute('aria-hidden')).toBe('true');
    expect(container.textContent.trim()).toBe('');
  });
});
