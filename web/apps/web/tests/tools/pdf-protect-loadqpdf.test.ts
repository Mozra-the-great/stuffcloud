import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { RawQpdf } from '../../src/tools/pdf-protect/load.ts';
import { stubObjectUrls } from '../pdf-helpers.ts';

/** The loader the worker uses, with the download and the glue of qpdf replaced by recorders. */
describe('loadQpdf', () => {
  const downloads: { url: string; options: Record<string, unknown> }[] = [];
  const glue = vi.fn();
  const raw: RawQpdf = {
    callMain: () => 0,
    FS: { writeFile: () => undefined, readFile: () => new Uint8Array(), init: () => undefined },
  };

  beforeEach(() => {
    downloads.length = 0;
    glue.mockReset();
    glue.mockResolvedValue(raw);
    vi.resetModules();
    vi.doMock('../../src/wasm/load.ts', () => ({
      loadAsset: (url: string, options: Record<string, unknown>) => {
        downloads.push({ url, options });
        const progress = options['onProgress'] as
          ((loaded: number, total: number) => void) | undefined;
        progress?.(10, 20);
        return Promise.resolve(new Uint8Array([1, 2, 3]));
      },
    }));
    vi.doMock('@neslinesli93/qpdf-wasm', () => ({ default: glue }));
  });

  afterEach(() => {
    vi.doUnmock('../../src/wasm/load.ts');
    vi.doUnmock('@neslinesli93/qpdf-wasm');
  });

  it('downloads the pinned file with the progress of the caller, and starts the glue at the address it was put behind', async () => {
    const urls = stubObjectUrls();
    const { loadQpdf, QPDF_WASM_BYTES } = await import('../../src/tools/pdf-protect/load.ts');
    const progress = vi.fn();
    const module = await loadQpdf(progress);
    expect(downloads).toHaveLength(1);
    expect(downloads[0]?.url).toContain('qpdf.wasm');
    expect(downloads[0]?.options['expectedBytes']).toBe(QPDF_WASM_BYTES);
    expect(progress.mock.calls).toEqual([[10, 20]]);
    expect(glue).toHaveBeenCalledTimes(1);
    const options = glue.mock.calls[0]?.[0] as { locateFile: () => string; noInitialRun: boolean };
    expect(options.noInitialRun).toBe(true);
    expect(options.locateFile()).toBe('blob:test/1');
    expect(urls.created).toHaveLength(1);
    expect(urls.revoked).toEqual(['blob:test/1']);
    expect(module.run(['--version'])).toEqual({ status: 0, errors: '' });
  });
});
