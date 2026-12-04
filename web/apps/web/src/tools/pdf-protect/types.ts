/**
 * The messages between the Protect PDF tool and its worker (ADR 0018). Everything here must survive
 * `postMessage` (structured clone): plain data, `Blob`s and typed arrays.
 */

/** Why a PDF cannot be protected or unlocked. Shown to the visitor as a sentence of the tool. */
export type ProtectIssue =
  /** Not a PDF, or too damaged to read. */
  | 'broken'
  | 'too-large'
  | 'out-of-memory'
  /** Protecting a file that already has a password (or restrictions): remove them first. */
  | 'already-protected'
  /** Unlocking a file that has no password and no restrictions. */
  | 'not-protected'
  /** The password the visitor gave opens nothing. */
  | 'wrong-password'
  /** The file has restrictions and the password given is not the owner password. */
  | 'owner-required'
  /** The finished file did not pass the check that it asks for the password. */
  | 'unverified'
  /** The PDF engine (a WebAssembly file of the app) could not be loaded or crashed. */
  | 'engine';

/** How much of the printing a viewer allows: everything, a low-resolution print, nothing. */
export type PrintRight = 'full' | 'low' | 'none';

/** What a viewer lets a reader do with a protected file; `true` is allowed. */
export interface Permissions {
  readonly print: PrintRight;
  /** Copy text and pictures out of the document. */
  readonly copy: boolean;
  /** Change the content of the pages. */
  readonly edit: boolean;
  /** Add comments and fill in form fields. */
  readonly annotate: boolean;
  /** Insert, delete and rotate pages. */
  readonly assemble: boolean;
}

/** The passwords and rights of a protected file. Either password may be empty, never both. */
export interface ProtectOptions {
  /** Needed to open the file; empty: the file opens without one. */
  readonly openPassword: string;
  /** Needed to lift the restrictions; empty: the tool picks one nobody knows. */
  readonly ownerPassword: string;
  readonly permissions: Permissions;
}

/** Reads what a PDF has: nothing, a password to open it, or restrictions only. */
export interface InspectInput {
  readonly kind: 'inspect';
  readonly file: Blob;
}

/** Loads the engine and does nothing else (so the page can show the download). */
export interface PrepareInput {
  readonly kind: 'prepare';
}

/** Writes a protected copy of `file`. */
export interface ProtectInput {
  readonly kind: 'protect';
  readonly file: Blob;
  readonly options: ProtectOptions;
}

/** Writes a copy of `file` without password and restrictions. */
export interface UnlockInput {
  readonly kind: 'unlock';
  readonly file: Blob;
  readonly password: string;
}

export type ProtectInputMessage = InspectInput | PrepareInput | ProtectInput | UnlockInput;

/** What the file has: `plain` (nothing), `password` (a password opens it), `restricted` (opens freely, with restrictions). */
export type Protection = 'plain' | 'password' | 'restricted';

export type InspectOutput =
  | { readonly kind: 'inspect'; readonly ok: true; readonly protection: Protection }
  | { readonly kind: 'inspect'; readonly ok: false; readonly issue: ProtectIssue };

export type PrepareOutput =
  | { readonly kind: 'prepare'; readonly ok: true }
  | { readonly kind: 'prepare'; readonly ok: false; readonly issue: 'engine' };

export type WriteOutput =
  | {
      readonly kind: 'protect' | 'unlock';
      readonly ok: true;
      readonly bytes: Uint8Array<ArrayBuffer>;
    }
  | { readonly kind: 'protect' | 'unlock'; readonly ok: false; readonly issue: ProtectIssue };

export type ProtectOutputMessage = InspectOutput | PrepareOutput | WriteOutput;
