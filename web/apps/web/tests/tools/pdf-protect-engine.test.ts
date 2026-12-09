import { createHash, createCipheriv } from 'node:crypto';
import { PDFArray, PDFDict, PDFDocument, PDFHexString, PDFName, PDFString, PDFRef } from 'pdf-lib';
import { describe, expect, it, vi } from 'vitest';
import { classify, inspectPdf, protectPdf, unlockPdf } from '../../src/tools/pdf-protect/engine.ts';
import { ALL_ALLOWED } from '../../src/tools/pdf-protect/options.ts';
import { MAX_TOTAL_INPUT_BYTES } from '../../src/pdf/limits.ts';
import type { ProtectOptions } from '../../src/tools/pdf-protect/types.ts';
import { makePdf } from '../pdf-fixtures.ts';
import { openWithPdfJs, pdfJsPasswordCode, realEngine, recorder } from '../qpdf-helpers.ts';

// Every test starts its own copy of the 1.3 MB engine: a slow runner needs more than the default 5 s.
vi.setConfig({ testTimeout: 30_000 });

const engine = realEngine();
const none = (): void => undefined;

async function plainPdf(pages = 3, text = 'SECRETTEXT'): Promise<Blob> {
  return new Blob([await makePdf(pages, { text })]);
}

async function protectedBytes(
  options: Partial<ProtectOptions>,
  source?: Blob,
): Promise<Uint8Array<ArrayBuffer>> {
  const result = await protectPdf(
    source ?? (await plainPdf()),
    { openPassword: 'open-pw', ownerPassword: '', permissions: ALL_ALLOWED, ...options },
    engine,
    none,
  );
  if (!result.ok) {
    throw new Error(`protect failed: ${result.issue}`);
  }
  return result.bytes;
}

const NEED = 1;
const WRONG = 2;

describe('protectPdf: what a viewer that is not qpdf makes of the file', () => {
  it('asks pdf.js for the password, rejects a wrong one and shows the pages with the right one', async () => {
    const bytes = await protectedBytes({});
    expect(await pdfJsPasswordCode(bytes)).toBe(NEED);
    expect(await pdfJsPasswordCode(bytes, 'wrong')).toBe(WRONG);
    expect(await pdfJsPasswordCode(bytes, '')).toBe(NEED);
    const opened = await openWithPdfJs(bytes, 'open-pw');
    expect(opened.pages).toBe(3);
    expect(opened.text).toBe('SECRETTEXT');
  });

  it('keeps the text out of the file: no plain text, no plain title, no readable font name', async () => {
    const document = await PDFDocument.create();
    document.setTitle('Quarterly-Report-Title');
    document.setAuthor('Author-Name-Here');
    document.addPage([300, 100]).drawText('SECRETTEXT', { x: 5, y: 50 });
    const source = new Blob([new Uint8Array(await document.save({ useObjectStreams: false }))]);
    const bytes = await protectedBytes({}, source);
    const raw = Buffer.from(bytes).toString('latin1');
    expect(raw).not.toContain('SECRETTEXT');
    expect(raw).not.toContain('Quarterly-Report-Title');
    expect(raw).not.toContain('Author-Name-Here');
    expect(raw).toContain('/Encrypt');
    const opened = await openWithPdfJs(bytes, 'open-pw');
    expect(opened.text).toBe('SECRETTEXT');
  });

  it('opens an owner-only file without a password and tells the viewer which rights it withholds', async () => {
    const bytes = await protectedBytes({
      openPassword: '',
      ownerPassword: 'owner-pw',
      permissions: { print: 'none', copy: false, edit: false, annotate: false, assemble: false },
    });
    const opened = await openWithPdfJs(bytes);
    expect(opened.text).toBe('SECRETTEXT');
    // pdf.js permission flags: 512 is copy for accessibility, which is never withheld
    expect(opened.permissions).toEqual([512]);
    // the owner password opens it too
    expect((await openWithPdfJs(bytes, 'owner-pw')).pages).toBe(3);
  });

  it('writes the rights that were chosen, one by one', async () => {
    const PRINT = 4;
    const MODIFY = 8;
    const COPY = 16;
    const ANNOTATE = 32;
    const FORMS = 256;
    const ASSEMBLE = 1024;
    const HIGH = 2048;
    const cases: readonly [Partial<ProtectOptions['permissions']>, readonly number[]][] = [
      [{}, [PRINT, MODIFY, COPY, ANNOTATE, FORMS, 512, ASSEMBLE, HIGH]],
      [{ print: 'low' }, [PRINT, MODIFY, COPY, ANNOTATE, FORMS, 512, ASSEMBLE]],
      [{ copy: false }, [PRINT, MODIFY, ANNOTATE, FORMS, 512, ASSEMBLE, HIGH]],
      [{ edit: false }, [PRINT, COPY, ANNOTATE, FORMS, 512, ASSEMBLE, HIGH]],
      [{ annotate: false }, [PRINT, MODIFY, COPY, 512, ASSEMBLE, HIGH]],
      [{ assemble: false }, [PRINT, MODIFY, COPY, ANNOTATE, FORMS, 512, HIGH]],
    ];
    for (const [change, expected] of cases) {
      // nothing withheld needs an open password, or there would be nothing to protect
      const open = Object.keys(change).length === 0 ? 'open-pw' : '';
      const bytes = await protectedBytes({
        openPassword: open,
        ownerPassword: 'owner-pw',
        permissions: { ...ALL_ALLOWED, ...change },
      });
      const found = (await openWithPdfJs(bytes, open === '' ? undefined : open)).permissions ?? [];
      expect(
        [...found].sort((a, b) => a - b),
        JSON.stringify(change),
      ).toEqual([...expected].sort((a, b) => a - b));
    }
  });

  it('gives a file that only has an open password every right, and nobody can act as its owner', async () => {
    const bytes = await protectedBytes({});
    const found = (await openWithPdfJs(bytes, 'open-pw')).permissions ?? [];
    expect(found).toContain(4);
    expect(found).toContain(16);
    // the made-up owner password of the fake random source is not the open password
    expect(await pdfJsPasswordCode(bytes, 'owner-nobody-knows')).toBeUndefined();
  });

  it('makes the owner password that the random source gave, never the open password', async () => {
    const seen: string[] = [];
    const spying = realEngine(() => {
      seen.push('asked');
      return 'generated-owner';
    });
    const result = await protectPdf(
      await plainPdf(),
      { openPassword: 'open-pw', ownerPassword: '', permissions: ALL_ALLOWED },
      spying,
      none,
    );
    expect(result.ok).toBe(true);
    expect(seen).toEqual(['asked']);
    if (result.ok) {
      expect(await pdfJsPasswordCode(result.bytes, 'generated-owner')).toBeUndefined();
    }
    // a given owner password is used and the random source is not asked
    const own = await protectPdf(
      await plainPdf(),
      { openPassword: 'open-pw', ownerPassword: 'mine', permissions: ALL_ALLOWED },
      spying,
      none,
    );
    expect(own.ok).toBe(true);
    expect(seen).toEqual(['asked']);
  });

  it('takes umlauts, emoji and spaces in a password', async () => {
    const password = 'Grüße aus Köln 🎉 ß';
    const bytes = await protectedBytes({ openPassword: password });
    expect(await pdfJsPasswordCode(bytes, password)).toBeUndefined();
    expect(await pdfJsPasswordCode(bytes, 'Gruesse')).toBe(WRONG);
  });

  it('takes passwords that look like options or argument files: the file opens with exactly them', async () => {
    for (const password of ['-x', '--bits=40', '@/input.pdf', '@/dev/null', '--', '-']) {
      const bytes = await protectedBytes({
        openPassword: password,
        ownerPassword: `${password}-owner`,
      });
      expect(await pdfJsPasswordCode(bytes), password).toBe(NEED);
      expect(await pdfJsPasswordCode(bytes, password), password).toBeUndefined();
      expect(await pdfJsPasswordCode(bytes, `${password}-owner`), password).toBeUndefined();
      const result = await unlockPdf(new Blob([bytes]), `${password}-owner`, engine, none);
      expect(result.ok, password).toBe(true);
    }
  });

  it('stores a full-width password as the plain one a viewer sends', async () => {
    const bytes = await protectedBytes({ openPassword: 'ｐａｓｓ１２３' });
    expect(await pdfJsPasswordCode(bytes, 'pass123')).toBeUndefined();
  });

  it('writes AES-256 revision 6 and a user entry that the spec algorithm verifies with node:crypto', async () => {
    const bytes = await protectedBytes({ openPassword: 'open-pw' });
    const document = await PDFDocument.load(bytes, {
      ignoreEncryption: true,
      updateMetadata: false,
    });
    const trailer = document.context.trailerInfo;
    const encrypt = document.context.lookup(trailer.Encrypt, PDFDict);
    expect(document.context.lookup(encrypt.get(PDFName.of('V')))?.toString()).toBe('5');
    expect(document.context.lookup(encrypt.get(PDFName.of('R')))?.toString()).toBe('6');
    const cf = document.context.lookup(encrypt.get(PDFName.of('CF')), PDFDict);
    const std = document.context.lookup(cf.get(PDFName.of('StdCF')), PDFDict);
    expect(std.get(PDFName.of('CFM'))?.toString()).toBe('/AESV3');
    const entry = (key: string): Uint8Array => {
      const value = document.context.lookup(encrypt.get(PDFName.of(key)));
      if (value instanceof PDFHexString || value instanceof PDFString) {
        return value.asBytes();
      }
      throw new Error(`no ${key}`);
    };
    const user = entry('U');
    expect(user).toHaveLength(48);
    expect(entry('UE')).toHaveLength(32);
    expect(entry('OE')).toHaveLength(32);
    expect(entry('Perms')).toHaveLength(16);
    expect(Buffer.from(hash2B('open-pw', user.subarray(32, 40)))).toEqual(
      Buffer.from(user.subarray(0, 32)),
    );
    expect(Buffer.from(hash2B('wrong', user.subarray(32, 40)))).not.toEqual(
      Buffer.from(user.subarray(0, 32)),
    );
    // the file ID of the trailer is an array of two strings, as the handler needs
    const id = document.context.lookup(trailer.ID, PDFArray);
    expect(id.size()).toBe(2);
    expect(trailer.Encrypt).toBeInstanceOf(PDFRef);
  });

  it('keeps what the file had: pages, text, title, outline', async () => {
    const document = await PDFDocument.create();
    document.setTitle('Kept-Title');
    document.addPage([300, 100]).drawText('SECRETTEXT', { x: 5, y: 50 });
    document.addPage([120, 100]);
    const outlines = document.context.register(
      document.context.obj({ Type: 'Outlines', Count: 0 }),
    );
    document.catalog.set(PDFName.of('Outlines'), outlines);
    const source = new Blob([new Uint8Array(await document.save({ useObjectStreams: false }))]);
    const locked = await protectedBytes({}, source);
    const unlocked = await unlockPdf(new Blob([locked]), 'open-pw', engine, none);
    expect(unlocked.ok).toBe(true);
    if (!unlocked.ok) {
      return;
    }
    const reopened = await PDFDocument.load(unlocked.bytes, { updateMetadata: false });
    expect(reopened.getPageCount()).toBe(2);
    expect(reopened.getTitle()).toBe('Kept-Title');
    expect(reopened.catalog.has(PDFName.of('Outlines'))).toBe(true);
    expect((await openWithPdfJs(unlocked.bytes)).text).toBe('SECRETTEXT');
  });

  it('uses a fresh random file key, salts and initialisation vectors for every file: the same file and passwords never give the same bytes', async () => {
    const source = await plainPdf();
    const first = await protectedBytes({}, source);
    const second = await protectedBytes({}, source);
    expect(Buffer.from(first).equals(Buffer.from(second))).toBe(false);
    const entries = async (bytes: Uint8Array<ArrayBuffer>): Promise<string[]> => {
      const document = await PDFDocument.load(bytes, {
        ignoreEncryption: true,
        updateMetadata: false,
      });
      const encrypt = document.context.lookup(document.context.trailerInfo.Encrypt, PDFDict);
      return ['U', 'UE', 'O', 'OE', 'Perms'].map((key) => {
        const value = document.context.lookup(encrypt.get(PDFName.of(key)));
        return value instanceof PDFHexString || value instanceof PDFString
          ? Buffer.from(value.asBytes()).toString('hex')
          : '';
      });
    };
    const [a, b] = [await entries(first), await entries(second)];
    for (let index = 0; index < a.length; index += 1) {
      expect(a[index], String(index)).not.toBe('');
      expect(a[index], String(index)).not.toBe(b[index]);
    }
  });

  it('reports its steps in order and ends at the last', async () => {
    const { steps, progress } = recorder();
    await protectPdf(
      await plainPdf(),
      { openPassword: 'a', ownerPassword: '', permissions: ALL_ALLOWED },
      engine,
      progress,
    );
    expect(steps.at(-1)).toEqual([5, 5]);
    expect(steps.every(([done, total]) => total === 5 && done >= 0 && done <= total)).toBe(true);
    const completed = steps.map(([done]) => done);
    expect([...completed].sort((a, b) => a - b)).toEqual(completed);
    expect(completed).toEqual(expect.arrayContaining([1, 2, 3, 4, 5]));
  });
});

/** Algorithm 2.B of ISO 32000-2 (the hash of revision 6), written here from the standard with node:crypto. */
function hash2B(password: string, salt: Uint8Array): Uint8Array {
  const pw = Buffer.from(password, 'utf8');
  const digest = (name: 'sha256' | 'sha384' | 'sha512', data: Buffer): Buffer =>
    createHash(name).update(data).digest();
  let k = digest('sha256', Buffer.concat([pw, salt]));
  let e = Buffer.alloc(1);
  for (let round = 0; round < 64 || (e[e.length - 1] ?? 0) > round - 32; round += 1) {
    const k1 = Buffer.concat(Array.from({ length: 64 }, () => Buffer.concat([pw, k])));
    const cipher = createCipheriv('aes-128-cbc', k.subarray(0, 16), k.subarray(16, 32));
    cipher.setAutoPadding(false);
    e = Buffer.concat([cipher.update(k1), cipher.final()]);
    const mod = e.subarray(0, 16).reduce((sum, byte) => sum + byte, 0) % 3;
    k = digest(mod === 0 ? 'sha256' : mod === 1 ? 'sha384' : 'sha512', e);
  }
  return k.subarray(0, 32);
}

describe('inspectPdf', () => {
  it('tells a plain file, a file with a password, a file with restrictions only', async () => {
    expect(await inspectPdf(await plainPdf(), engine, none)).toEqual({
      kind: 'inspect',
      ok: true,
      protection: 'plain',
    });
    const locked = new Blob([await protectedBytes({})]);
    expect(await inspectPdf(locked, engine, none)).toEqual({
      kind: 'inspect',
      ok: true,
      protection: 'password',
    });
    const restricted = new Blob([
      await protectedBytes({
        openPassword: '',
        ownerPassword: 'o',
        permissions: { ...ALL_ALLOWED, copy: false },
      }),
    ]);
    expect(await inspectPdf(restricted, engine, none)).toEqual({
      kind: 'inspect',
      ok: true,
      protection: 'restricted',
    });
  });

  it('calls junk, an empty file and a cut-off file broken', async () => {
    const whole = await makePdf(2);
    for (const blob of [new Blob(['junk']), new Blob([]), new Blob([whole.subarray(0, 200)])]) {
      expect(await inspectPdf(blob, engine, none)).toEqual({
        kind: 'inspect',
        ok: false,
        issue: 'broken',
      });
    }
  });

  it('reads a file with junk in front of the header (qpdf finds the offsets again)', async () => {
    const withJunk = new Blob([Buffer.from('JUNK' + String.fromCharCode(10)), await makePdf(2)]);
    expect(await inspectPdf(withJunk, engine, none)).toEqual({
      kind: 'inspect',
      ok: true,
      protection: 'plain',
    });
  });

  it('calls a file whose object offsets are wrong broken: qpdf cannot use it either', async () => {
    const text = Buffer.from(await makePdf(2))
      .toString('latin1')
      .replace(/(\d{10}) 00000 n/, '0000000099 00000 n');
    const damaged = new Blob([Buffer.from(text, 'latin1')]);
    expect(await inspectPdf(damaged, engine, none)).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'broken',
    });
  });

  it('refuses a file over the memory guard without reading it', async () => {
    const huge = new Blob([]);
    Object.defineProperty(huge, 'size', { value: MAX_TOTAL_INPUT_BYTES + 1 });
    expect(await inspectPdf(huge, engine, none)).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'too-large',
    });
    const edge = new Blob([await makePdf(1)]);
    Object.defineProperty(edge, 'size', { value: MAX_TOTAL_INPUT_BYTES });
    expect((await inspectPdf(edge, engine, none)).kind).toBe('inspect');
  });

  it('reports the two steps and the share of the engine download as a fraction of the first', async () => {
    const { steps, progress } = recorder();
    await inspectPdf(await plainPdf(), engine, progress);
    expect(steps.at(-2)).toEqual([1, 2]);
    expect(steps.at(-1)).toEqual([2, 2]);
  });
});

describe('protectPdf: what it refuses', () => {
  const options: ProtectOptions = {
    openPassword: 'a',
    ownerPassword: '',
    permissions: ALL_ALLOWED,
  };

  it('does not protect a protected file again, whether it has a password or only restrictions', async () => {
    const locked = new Blob([await protectedBytes({})]);
    expect(await protectPdf(locked, options, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'already-protected',
    });
    const restricted = new Blob([
      await protectedBytes({
        openPassword: '',
        ownerPassword: 'o',
        permissions: { ...ALL_ALLOWED, edit: false },
      }),
    ]);
    expect(await protectPdf(restricted, options, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'already-protected',
    });
  });

  it('calls a file that is no PDF broken', async () => {
    expect(await protectPdf(new Blob(['nope']), options, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'broken',
    });
  });

  it('refuses a file over the memory guard', async () => {
    const huge = new Blob([]);
    Object.defineProperty(huge, 'size', { value: MAX_TOTAL_INPUT_BYTES + 1 });
    expect(await protectPdf(huge, options, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'too-large',
    });
  });

  it('throws for options that the form never lets through (the worker checks them first)', async () => {
    await expect(
      protectPdf(await plainPdf(), { ...options, openPassword: '' }, engine, none),
    ).rejects.toThrow('the options of the protection are not valid');
  });
});

describe('unlockPdf', () => {
  it('removes the password: pdf.js and pdf-lib open the result without one, and its text is still there', async () => {
    const locked = new Blob([await protectedBytes({})]);
    const result = await unlockPdf(locked, 'open-pw', engine, none);
    expect(result.ok).toBe(true);
    if (!result.ok) {
      return;
    }
    expect(await pdfJsPasswordCode(result.bytes)).toBeUndefined();
    expect((await openWithPdfJs(result.bytes)).text).toBe('SECRETTEXT');
    expect((await PDFDocument.load(result.bytes)).getPageCount()).toBe(3);
    expect(Buffer.from(result.bytes).toString('latin1')).not.toContain('/Encrypt');
  });

  it('answers a wrong password with its own issue, and the empty password for a file that needs one', async () => {
    const locked = new Blob([await protectedBytes({})]);
    expect(await unlockPdf(locked, 'nope', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'wrong-password',
    });
    expect(await unlockPdf(locked, '', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'wrong-password',
    });
    expect(await unlockPdf(locked, 'open-pw ', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'wrong-password',
    });
    expect(await unlockPdf(locked, 'OPEN-PW', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'wrong-password',
    });
  });

  it('finds the password in the spelling it was stored in: decomposed, composed or full-width', async () => {
    const composed = String.fromCharCode(0xe9) + 'lan';
    const decomposed = 'e' + String.fromCharCode(0x301) + 'lan';
    const locked = new Blob([await protectedBytes({ openPassword: composed })]);
    expect((await unlockPdf(locked, decomposed, engine, none)).ok).toBe(true);
    const wide = new Blob([await protectedBytes({ openPassword: 'pass' })]);
    expect((await unlockPdf(wide, 'ｐａｓｓ', engine, none)).ok).toBe(true);
  });

  it('says a plain file has nothing to remove and a broken one is broken', async () => {
    expect(await unlockPdf(await plainPdf(), 'x', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'not-protected',
    });
    expect(await unlockPdf(new Blob(['junk']), 'x', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'broken',
    });
  });

  it('lifts restrictions with the open password, the owner password and, for a file that opens freely, with none', async () => {
    const restricted = new Blob([
      await protectedBytes({
        openPassword: 'open-pw',
        ownerPassword: 'owner-pw',
        permissions: { ...ALL_ALLOWED, copy: false },
      }),
    ]);
    for (const password of ['open-pw', 'owner-pw']) {
      const unlocked = await unlockPdf(restricted, password, engine, none);
      expect(unlocked.ok, password).toBe(true);
      if (unlocked.ok) {
        expect(await pdfJsPasswordCode(unlocked.bytes), password).toBeUndefined();
        expect((await openWithPdfJs(unlocked.bytes)).permissions, password).toBeNull();
      }
    }
    // Neither the empty password nor a wrong one opens a file that asks for one.
    for (const password of ['', 'wrong-pw']) {
      expect(await unlockPdf(restricted, password, engine, none), password).toEqual({
        kind: 'unlock',
        ok: false,
        issue: 'wrong-password',
      });
    }
  });

  it('lifts the restrictions of a file that opens without a password, with no password and with any typed text', async () => {
    const onlyRestricted = new Blob([
      await protectedBytes({
        openPassword: '',
        ownerPassword: 'owner-pw',
        permissions: { ...ALL_ALLOWED, print: 'none' },
      }),
    ]);
    // The empty text, the owner password and a text that is no password at all end the same way.
    for (const password of ['', 'owner-pw', 'not-a-password']) {
      const unlocked = await unlockPdf(onlyRestricted, password, engine, none);
      expect(unlocked.ok, password).toBe(true);
      if (unlocked.ok) {
        expect(await pdfJsPasswordCode(unlocked.bytes), password).toBeUndefined();
        const opened = await openWithPdfJs(unlocked.bytes);
        expect(opened.permissions, password).toBeNull();
        expect(opened.pages, password).toBe(3);
      }
    }
  });

  it('unlocks a file with a password and no restrictions with that password, which is the open password', async () => {
    const locked = new Blob([await protectedBytes({ openPassword: 'only-open' })]);
    expect((await unlockPdf(locked, 'only-open', engine, none)).ok).toBe(true);
  });

  it('refuses a file over the memory guard', async () => {
    const huge = new Blob([]);
    Object.defineProperty(huge, 'size', { value: MAX_TOTAL_INPUT_BYTES + 1 });
    expect(await unlockPdf(huge, 'x', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'too-large',
    });
  });

  it('reports its steps', async () => {
    const locked = new Blob([await protectedBytes({})]);
    const { steps, progress } = recorder();
    await unlockPdf(locked, 'open-pw', engine, progress);
    expect(steps.at(-1)).toEqual([4, 4]);
    expect(steps.map(([done]) => done)).toEqual(expect.arrayContaining([1, 2, 3, 4]));
  });
});

describe('classify', () => {
  it('calls memory failures of the browsers out of memory and everything else an engine failure', () => {
    for (const message of [
      'Array buffer allocation failed',
      'Invalid array length',
      'WebAssembly.Memory(): could not allocate memory',
      'Aborted(OOM)',
      'out of memory',
      'Cannot enlarge memory arrays',
      'Invalid typed array length: buffer length',
    ]) {
      expect(classify(new RangeError(message)), message).toBe('out-of-memory');
      expect(classify({ message }), message).toBe('out-of-memory');
    }
    expect(classify(new Error('unreachable'))).toBe('engine');
    expect(classify('some text')).toBe('engine');
    expect(classify('Aborted(OOM)')).toBe('out-of-memory');
    expect(classify(undefined)).toBe('engine');
    expect(classify(null)).toBe('engine');
    expect(classify({})).toBe('engine');
    expect(classify('')).toBe('engine');
  });

  it('turns a failure of the engine during a job into an issue, not a throw', async () => {
    const failing = {
      ...engine,
      load: () => Promise.reject(new RangeError('Array buffer allocation failed')),
    };
    expect(await inspectPdf(await plainPdf(), failing, none)).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'out-of-memory',
    });
    const broken = {
      ...engine,
      load: () => Promise.reject(new Error('the file could not be loaded (status 404)')),
    };
    expect(
      await protectPdf(
        await plainPdf(),
        { openPassword: 'a', ownerPassword: '', permissions: ALL_ALLOWED },
        broken,
        none,
      ),
    ).toEqual({ kind: 'protect', ok: false, issue: 'engine' });
    expect(await unlockPdf(await plainPdf(), 'a', broken, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'engine',
    });
  });
});
