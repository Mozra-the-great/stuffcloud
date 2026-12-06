import { fitsInputLimit } from '../../pdf/limits.ts';
import { encryptArguments, optionsProblem, passwordCandidates, storedPassword } from './options.ts';
import { isDone, type QpdfLoader, type QpdfModule } from './qpdf.ts';
import type {
  InspectOutput,
  Permissions,
  ProtectIssue,
  ProtectOptions,
  Protection,
  WriteOutput,
} from './types.ts';

/**
 * The work of the Protect PDF tool on top of qpdf (Apache-2.0) compiled to WebAssembly (ADR 0018).
 * It runs in a worker (`worker.ts`) and in unit tests; nothing here touches the DOM, and the
 * module is a parameter, so the logic is tested without the 1.3 MB file. Each call creates its
 * own instance of qpdf: the memory of a big file goes away with the instance, and one job never
 * sees the files of another.
 */

const INPUT = '/input.pdf';
const OUTPUT = '/output.pdf';
const PASSWORD = '/password';
const REPORT = '/report.json';

/** What a job needs from the outside. */
export interface EngineDeps {
  /** Starts an instance of qpdf (and reports the download of the engine when it is the first). */
  readonly load: QpdfLoader;
  /** A password nobody knows, for the owner of a file that only has an open password. */
  readonly randomOwner: () => string;
}

/** Steps a job reports: `completed` of `total`. */
export type Progress = (completed: number, total: number) => void;

/** Memory errors of the browsers and of the WebAssembly runtime ("Aborted(OOM)", "could not allocate memory"). */
const MEMORY_ERROR = /alloc|memory|array length|buffer length|\boom\b/i;

/** The message of anything thrown; errors of another realm (a worker) are not `instanceof Error` here. */
function messageOf(error: unknown): string {
  if (typeof error === 'object' && error !== null && 'message' in error) {
    return String(error.message);
  }
  // Stryker disable next-line StringLiteral: any other text is no memory message either, so "" and a made-up text end the same way
  return typeof error === 'string' ? error : '';
}

/** What went wrong in the engine, as the visitor needs to hear it. */
export function classify(error: unknown): ProtectIssue {
  return MEMORY_ERROR.test(messageOf(error)) ? 'out-of-memory' : 'engine';
}

const fail = (issue: ProtectIssue): { ok: false; issue: ProtectIssue } => ({ ok: false, issue });

/** What qpdf says (in English, whatever the language of the page) when the password is missing or wrong. */
const INVALID_PASSWORD = /invalid password/i;

/** The state of a file as `qpdf --requires-password` and `--check` tell it. */
type Probe =
  /** Encrypted, and the password given (none, or the one of the file) does not open it. */
  | 'needed'
  /** Encrypted, and the password given (or none) opens it. */
  | 'open'
  | 'plain'
  | 'broken';

function writeText(module: QpdfModule, path: string, text: string): void {
  module.FS.writeFile(path, new TextEncoder().encode(text));
}

/** Asks qpdf whether `file` opens with `password` (none: as it is): exit 3 it is encrypted and opens, 2 with "invalid password" it needs one, 2 otherwise it is not encrypted or cannot be read. */
function probe(module: QpdfModule, file: string, password: string | undefined): Probe {
  const withPassword = password !== undefined;
  if (withPassword) {
    writeText(module, PASSWORD, password);
  }
  const { status, errors } = module.run([
    '--requires-password',
    ...(withPassword ? [`--password-file=${PASSWORD}`] : []),
    file,
  ]);
  if (status === 3) {
    return 'open';
  }
  if (status === 0 || INVALID_PASSWORD.test(errors)) {
    return 'needed';
  }
  // 2 without a word about a password: the file has nothing to open, or it is no PDF.
  return isDone(module.run(['--check', file]).status) ? 'plain' : 'broken';
}

/** What qpdf reports of the encryption of a file. */
interface EncryptionReport {
  readonly encrypted: boolean;
  readonly ownerMatched: boolean;
  readonly userMatched: boolean;
  /** Revision of the security handler (6 is AES-256). */
  readonly revision: number;
  readonly version: number;
  readonly method: string;
  readonly printHigh: boolean;
  readonly printLow: boolean;
  readonly extract: boolean;
  readonly modifyOther: boolean;
  readonly annotations: boolean;
  readonly forms: boolean;
  readonly assembly: boolean;
}

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

/** The report of qpdf's JSON (`--json-key=encrypt`), or `undefined` when it does not have the shape this version writes. */
export function readEncryption(text: string): EncryptionReport | undefined {
  let json: unknown;
  // Stryker disable BlockStatement: without the return `json` stays `undefined`, which the check below turns into `undefined` too
  try {
    json = JSON.parse(text);
  } catch {
    return undefined;
  }
  // Stryker restore BlockStatement
  const encrypt = isRecord(json) ? json['encrypt'] : undefined;
  if (!isRecord(encrypt)) {
    return undefined;
  }
  const { capabilities, parameters } = encrypt;
  if (!isRecord(capabilities) || !isRecord(parameters)) {
    return undefined;
  }
  const flags = {
    encrypted: encrypt['encrypted'],
    ownerMatched: encrypt['ownerpasswordmatched'],
    userMatched: encrypt['userpasswordmatched'],
    printHigh: capabilities['printhigh'],
    printLow: capabilities['printlow'],
    extract: capabilities['extract'],
    modifyOther: capabilities['modifyother'],
    annotations: capabilities['modifyannotations'],
    forms: capabilities['modifyforms'],
    assembly: capabilities['modifyassembly'],
  };
  const numbers = { revision: parameters['R'], version: parameters['V'] };
  const { method } = parameters;
  if (
    !Object.values(flags).every((value) => typeof value === 'boolean') ||
    typeof numbers.revision !== 'number' ||
    typeof numbers.version !== 'number' ||
    typeof method !== 'string'
  ) {
    return undefined;
  }
  return {
    ...(flags as Record<keyof typeof flags, boolean>),
    ...(numbers as { revision: number; version: number }),
    method,
  };
}

/** Writes qpdf's report on the encryption of `file` (opened with `password`) and reads it. */
function report(module: QpdfModule, file: string, password: string): EncryptionReport | undefined {
  writeText(module, PASSWORD, password);
  const { status } = module.run([
    '--json',
    '--json-key=encrypt',
    `--password-file=${PASSWORD}`,
    file,
    REPORT,
  ]);
  if (!isDone(status)) {
    return undefined;
  }
  return readEncryption(new TextDecoder().decode(module.FS.readFile(REPORT)));
}

function limitsAllow(file: Blob): boolean {
  return fitsInputLimit(file.size);
}

async function readBytes(blob: Blob): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await blob.arrayBuffer());
}

/** Starts qpdf with the file in its memory: the bytes of the visitor's file are copied once. */
async function open(
  file: Blob,
  deps: EngineDeps,
  progress: Progress,
  total: number,
): Promise<QpdfModule> {
  const bytes = await readBytes(file);
  const module = await deps.load((loaded, size) => {
    progress(loaded / size, total);
  });
  module.FS.writeFile(INPUT, bytes);
  progress(1, total);
  return module;
}

/** Whether the rights the report names are the ones that were asked for. */
export function rightsMatch(found: EncryptionReport, asked: Permissions): boolean {
  return (
    found.printHigh === (asked.print === 'full') &&
    found.printLow === (asked.print !== 'none') &&
    found.extract === asked.copy &&
    found.modifyOther === asked.edit &&
    found.annotations === asked.annotate &&
    found.forms === asked.annotate &&
    found.assembly === asked.assemble
  );
}

function isRestricted(found: EncryptionReport): boolean {
  return !(
    found.printHigh &&
    found.printLow &&
    found.extract &&
    found.modifyOther &&
    found.annotations &&
    found.forms &&
    found.assembly
  );
}

/** Tells what protection a PDF has: none, a password to open it, or restrictions only. */
export async function inspectPdf(
  file: Blob,
  deps: EngineDeps,
  progress: Progress,
): Promise<InspectOutput> {
  if (!limitsAllow(file)) {
    return { kind: 'inspect', ...fail('too-large') };
  }
  try {
    const module = await open(file, deps, progress, 2);
    const state = probe(module, INPUT, undefined);
    progress(2, 2);
    if (state === 'broken') {
      return { kind: 'inspect', ...fail('broken') };
    }
    const protection: Protection =
      state === 'plain' ? 'plain' : state === 'needed' ? 'password' : 'restricted';
    return { kind: 'inspect', ok: true, protection };
  } catch (error: unknown) {
    return { kind: 'inspect', ...fail(classify(error)) };
  }
}

/**
 * Writes a copy of `file` that asks for the password(s) of `options` and carries the rights of
 * `options` (AES-256). The copy is read again with the passwords before it is returned: a file
 * that does not ask for the password, or that holds other rights than the ones chosen, is never given out.
 */
export async function protectPdf(
  file: Blob,
  options: ProtectOptions,
  deps: EngineDeps,
  progress: Progress,
): Promise<WriteOutput> {
  if (optionsProblem(options) !== undefined) {
    throw new TypeError('the options of the protection are not valid');
  }
  if (!limitsAllow(file)) {
    return { kind: 'protect', ...fail('too-large') };
  }
  try {
    const module = await open(file, deps, progress, 5);
    const state = probe(module, INPUT, undefined);
    progress(2, 5);
    if (state === 'broken') {
      return { kind: 'protect', ...fail('broken') };
    }
    if (state !== 'plain') {
      return { kind: 'protect', ...fail('already-protected') };
    }
    const owner = options.ownerPassword === '' ? deps.randomOwner() : options.ownerPassword;
    const { status } = module.run(
      encryptArguments(INPUT, OUTPUT, options.openPassword, owner, options.permissions),
    );
    progress(3, 5);
    if (!isDone(status)) {
      return { kind: 'protect', ...fail('broken') };
    }
    if (!verifyProtected(module, options)) {
      return { kind: 'protect', ...fail('unverified') };
    }
    progress(4, 5);
    const bytes = module.FS.readFile(OUTPUT) as Uint8Array<ArrayBuffer>;
    progress(5, 5);
    return { kind: 'protect', ok: true, bytes };
  } catch (error: unknown) {
    return { kind: 'protect', ...fail(classify(error)) };
  }
}

/** The check of a new file: it is encrypted with AES-256, asks for the open password (when there is one) and holds the chosen rights. */
function verifyProtected(module: QpdfModule, options: ProtectOptions): boolean {
  const hasOpen = options.openPassword !== '';
  const without = probe(module, OUTPUT, undefined);
  if (without !== (hasOpen ? 'needed' : 'open')) {
    return false;
  }
  const secret = storedPassword(hasOpen ? options.openPassword : options.ownerPassword);
  if (probe(module, OUTPUT, secret) !== 'open') {
    return false;
  }
  const found = report(module, OUTPUT, secret);
  const fine =
    found !== undefined &&
    found.encrypted &&
    found.version === 5 &&
    found.revision === 6 &&
    found.method === 'AESv3' &&
    (hasOpen ? found.userMatched : found.ownerMatched) &&
    rightsMatch(found, options.permissions);
  if (!fine || !hasOpen || options.ownerPassword === '') {
    return fine;
  }
  // Both passwords were chosen: the owner password has to be the one that holds the owner rights.
  const owner = storedPassword(options.ownerPassword);
  return (
    probe(module, OUTPUT, owner) === 'open' && report(module, OUTPUT, owner)?.ownerMatched === true
  );
}

/**
 * Writes a copy of `file` without password and without restrictions. The password is tried as
 * typed and in the two Unicode normalisations a viewer may have used. A file with restrictions is
 * only unlocked with its owner password: the open password does not grant the right to lift them.
 */
export async function unlockPdf(
  file: Blob,
  password: string,
  deps: EngineDeps,
  progress: Progress,
): Promise<WriteOutput> {
  if (!limitsAllow(file)) {
    return { kind: 'unlock', ...fail('too-large') };
  }
  try {
    const module = await open(file, deps, progress, 4);
    const state = probe(module, INPUT, undefined);
    progress(2, 4);
    if (state === 'broken') {
      return { kind: 'unlock', ...fail('broken') };
    }
    if (state === 'plain') {
      return { kind: 'unlock', ...fail('not-protected') };
    }
    const accepted = passwordCandidates(password).find(
      (candidate) => probe(module, INPUT, candidate) === 'open',
    );
    if (accepted === undefined) {
      return { kind: 'unlock', ...fail('wrong-password') };
    }
    const found = report(module, INPUT, accepted);
    if (found === undefined) {
      return { kind: 'unlock', ...fail('broken') };
    }
    if (isRestricted(found) && !found.ownerMatched) {
      return { kind: 'unlock', ...fail('owner-required') };
    }
    progress(3, 4);
    writeText(module, PASSWORD, accepted);
    const { status } = module.run(['--decrypt', `--password-file=${PASSWORD}`, INPUT, OUTPUT]);
    if (!isDone(status)) {
      return { kind: 'unlock', ...fail('broken') };
    }
    if (probe(module, OUTPUT, undefined) !== 'plain') {
      return { kind: 'unlock', ...fail('unverified') };
    }
    const bytes = module.FS.readFile(OUTPUT) as Uint8Array<ArrayBuffer>;
    progress(4, 4);
    return { kind: 'unlock', ok: true, bytes };
  } catch (error: unknown) {
    return { kind: 'unlock', ...fail(classify(error)) };
  }
}
