import {
  PDFArray,
  PDFBool,
  type PDFContext,
  PDFDict,
  PDFName,
  PDFNumber,
  type PDFObject,
  PDFRef,
  PDFStream,
} from 'pdf-lib';

/**
 * Walks over the objects of a document: every dictionary (also the ones written directly inside
 * other objects), what the roots of the file still reach, and the digital-signature test the tools
 * that rewrite a file share (ADR 0018, ADR 0022).
 */

/**
 * The dictionaries of every object of the file, streams through their dictionary, and the
 * dictionaries written directly inside them (an annotation inside an `Annots` array has no number).
 */
export function dictionaries(context: PDFContext): PDFDict[] {
  const found: PDFDict[] = [];
  const pending: PDFObject[] = context.enumerateIndirectObjects().map(([, object]) => object);
  while (pending.length > 0) {
    const next = pending.pop();
    if (next instanceof PDFStream) {
      pending.push(next.dict);
    } else if (next instanceof PDFDict) {
      found.push(next);
      for (const value of next.values()) {
        pending.push(value);
      }
    } else if (next instanceof PDFArray) {
      for (const item of next.asArray()) {
        pending.push(item);
      }
    }
  }
  return found;
}

/** Whether the file holds a digital signature (a dictionary with a `ByteRange`): any change to the file makes it invalid. */
export function hasSignature(context: PDFContext): boolean {
  return dictionaries(context).some((dict) => dict.has(PDFName.of('ByteRange')));
}

/** `12 0` for the reference `12 0 R`. */
export const keyOf = (ref: PDFRef): string =>
  `${String(ref.objectNumber)} ${String(ref.generationNumber)}`;

/**
 * Removes every object that the page tree, the catalog and the other roots of the file no longer
 * reach (what a stripped entry pointed at, and whatever older versions of a file left behind).
 * Returns how many objects went.
 */
export function removeUnreachable(context: PDFContext): number {
  const reached = new Set<string>();
  // A root a file does not have (no `Encrypt`) is `undefined`: no branch below takes it.
  const pending: (PDFObject | undefined)[] = [
    context.trailerInfo.Root,
    context.trailerInfo.Encrypt,
    context.trailerInfo.Info,
  ];
  while (pending.length > 0) {
    const next = pending.pop();
    if (next instanceof PDFRef) {
      const key = keyOf(next);
      if (!reached.has(key)) {
        reached.add(key);
        pending.push(context.lookup(next));
      }
    } else if (next instanceof PDFDict) {
      for (const value of next.values()) {
        pending.push(value);
      }
    } else if (next instanceof PDFArray) {
      for (const item of next.asArray()) {
        pending.push(item);
      }
    } else if (next instanceof PDFStream) {
      pending.push(next.dict);
    }
  }
  const gone = context
    .enumerateIndirectObjects()
    .map(([ref]) => ref)
    .filter((ref) => !reached.has(keyOf(ref)));
  for (const ref of gone) {
    context.delete(ref);
  }
  return gone.length;
}

/** The value of an entry or reference when it is an object of the wanted kind; anything else (files in the wild have them) counts as absent. */
export function lookupAs<T extends PDFObject>(
  context: PDFContext,
  value: PDFObject | undefined,
  is: (candidate: PDFObject | undefined) => candidate is T,
): T | undefined {
  const found = context.lookup(value);
  return is(found) ? found : undefined;
}

export const isName = (value: PDFObject | undefined): value is PDFName => value instanceof PDFName;
export const isDict = (value: PDFObject | undefined): value is PDFDict => value instanceof PDFDict;
export const isArray = (value: PDFObject | undefined): value is PDFArray =>
  value instanceof PDFArray;
export const isStream = (value: PDFObject | undefined): value is PDFStream =>
  value instanceof PDFStream;
export const isNumber = (value: PDFObject | undefined): value is PDFNumber =>
  value instanceof PDFNumber;
export const isBool = (value: PDFObject | undefined): value is PDFBool => value instanceof PDFBool;
