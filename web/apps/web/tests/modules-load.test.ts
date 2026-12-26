import { describe, expect, it } from 'vitest';

// These modules compute something while they load. With an error there every test file that imports them stops before
// its first test: no test fails, and Stryker counts the mutant neither as caught nor as alive (`RuntimeError`, #553). So each
// is loaded within a test here. Never import one of them at the top of this file.
describe('a module that computes while it loads', () => {
  it('makes the table of the CRC-32', async () => {
    const { crc32 } = await import('../src/pdf/crc32.ts');
    // The check value of CRC-32/ISO-HDLC.
    expect(crc32(new TextEncoder().encode('123456789'))).toBe(0xcbf43926);
  });

  it('reads the Huffman tables of the grey JPEG', async () => {
    const { encodeGreyJpeg } = await import('../src/tools/pdf-compress/grey-jpeg.ts');
    const raster = { width: 1, height: 1, data: new Uint8ClampedArray([9, 9, 9, 255]) };
    expect([...encodeGreyJpeg(raster, 90).subarray(0, 2)]).toEqual([0xff, 0xd8]);
  });

  it('makes the segmenters of the counters', async () => {
    const { countText } = await import('../src/tools/textops/count.ts');
    expect(countText('two words')).toMatchObject({ characters: 9, words: 2 });
  });
});
