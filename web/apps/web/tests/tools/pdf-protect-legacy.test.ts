import { describe, expect, it, vi } from 'vitest';
import { inspectPdf, unlockPdf } from '../../src/tools/pdf-protect/engine.ts';
import { makePdf } from '../pdf-fixtures.ts';
import { openWithPdfJs, pdfJsPasswordCode, realEngine } from '../qpdf-helpers.ts';

vi.setConfig({ testTimeout: 30_000 });

const engine = realEngine();
const none = (): void => undefined;

/** A file protected the way older tools do it (qpdf itself writes them here: the tool never does). */
async function legacy(
  bits: '40' | '128',
  extra: readonly string[],
): Promise<Uint8Array<ArrayBuffer>> {
  const module = await engine.load();
  module.FS.writeFile('/in.pdf', await makePdf(2, { text: 'OLDFILE' }));
  const { status } = module.run([
    '/in.pdf',
    '--allow-weak-crypto',
    '--encrypt',
    'user1',
    'owner1',
    bits,
    ...extra,
    '--',
    '/out.pdf',
  ]);
  expect(status).toBe(0);
  return new Uint8Array(module.FS.readFile('/out.pdf'));
}

describe.each([
  ['RC4 40 bit', '40', []],
  ['RC4 128 bit', '128', ['--use-aes=n']],
  ['AES 128 bit', '128', ['--use-aes=y']],
] as const)('a file protected with %s', (_name, bits, extra) => {
  it('is recognised, and its password removed with the user password', async () => {
    const bytes = await legacy(bits, extra);
    expect(await pdfJsPasswordCode(bytes)).toBe(1);
    expect(await inspectPdf(new Blob([bytes]), engine, none)).toEqual({
      kind: 'inspect',
      ok: true,
      protection: 'password',
    });
    const result = await unlockPdf(new Blob([bytes]), 'user1', engine, none);
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(await pdfJsPasswordCode(result.bytes)).toBeUndefined();
      expect((await openWithPdfJs(result.bytes)).text).toBe('OLDFILE');
    }
  });

  it('says a wrong password is wrong, and unlocks with the owner password', async () => {
    const bytes = await legacy(bits, extra);
    expect(await unlockPdf(new Blob([bytes]), 'nope', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'wrong-password',
    });
    expect((await unlockPdf(new Blob([bytes]), 'owner1', engine, none)).ok).toBe(true);
  });
});

describe('a file with an open password and restrictions, protected the old way', () => {
  it('loses them with the open password and with the owner password', async () => {
    const bytes = await legacy('128', ['--use-aes=y', '--print=none']);
    expect(await pdfJsPasswordCode(bytes)).toBe(1);
    for (const password of ['user1', 'owner1']) {
      const result = await unlockPdf(new Blob([bytes]), password, engine, none);
      expect(result.ok, password).toBe(true);
      if (result.ok) {
        expect(await pdfJsPasswordCode(result.bytes), password).toBeUndefined();
        expect((await openWithPdfJs(result.bytes)).permissions, password).toBeNull();
      }
    }
    expect(await unlockPdf(new Blob([bytes]), 'nope', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'wrong-password',
    });
  });
});
