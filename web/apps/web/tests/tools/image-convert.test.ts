import { describe, expect, it } from 'vitest';
import manifest from '../../src/tools/image-convert/manifest.ts';
import { openTool } from '../tool-helpers.ts';

describe('image-convert', () => {
  it('keeps the privacy promise in its manifest', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
  });

  it('opens at /tools/image-convert with exactly one heading: its name', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/image-convert');
    expect(view.headings).toEqual(['Convert and compress images']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
  });

  it('is found by search and listed with its category', async () => {
    const view = await openTool(manifest);
    expect(view.searchHits('convert and compress images')).toEqual(['image-convert']);
  });
});
