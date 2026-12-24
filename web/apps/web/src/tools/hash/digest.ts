/**
 * Message digests: the algorithms, digests of a text and what a pasted checksum is. Text is hashed by WebCrypto
 * (`crypto.subtle.digest`); a file is hashed piece by piece in the worker (`hasher.ts`), and the page does not load
 * that code. The two paths are tested against each other.
 *
 * SHA-1 is offered for checking downloads and old checksums only: collisions can be made on purpose, so it
 * must never be trusted to prove that a file was not tampered with. The page says so.
 */

export const ALGORITHMS = ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512'] as const;
export type HashAlgorithm = (typeof ALGORITHMS)[number];

/** The digest of one input under every algorithm, as lowercase hexadecimal. */
export type Digests = Readonly<Record<HashAlgorithm, string>>;

/** Length of the digest in bytes. */
export const DIGEST_BYTES: Readonly<Record<HashAlgorithm, number>> = {
  'SHA-1': 20,
  'SHA-256': 32,
  'SHA-384': 48,
  'SHA-512': 64,
};

/** Lowercase hexadecimal. */
export function toHex(bytes: Uint8Array): string {
  let text = '';
  for (const byte of bytes) {
    text += byte.toString(16).padStart(2, '0');
  }
  return text;
}

/** The bytes of a hexadecimal text of even length (case does not matter); the text is already checked. */
export function fromHex(hex: string): Uint8Array {
  const bytes = new Uint8Array(hex.length / 2);
  // Stryker disable next-line EqualityOperator: with `<=` the write to `bytes[bytes.length]` of a typed array is dropped
  for (let index = 0; index < bytes.length; index += 1) {
    bytes[index] = Number.parseInt(hex.slice(index * 2, index * 2 + 2), 16);
  }
  return bytes;
}

/** Standard Base64 with padding. */
export function toBase64(bytes: Uint8Array): string {
  let binary = '';
  for (const byte of bytes) {
    binary += String.fromCharCode(byte);
  }
  return btoa(binary);
}

/** The digest of `data` under every algorithm, through WebCrypto. */
export async function digestBytes(data: Uint8Array<ArrayBuffer>): Promise<Digests> {
  const entries = await Promise.all(
    ALGORITHMS.map(
      async (algorithm) =>
        [algorithm, toHex(new Uint8Array(await crypto.subtle.digest(algorithm, data)))] as const,
    ),
  );
  return Object.fromEntries(entries) as Digests;
}

/** The digest of a text, encoded as UTF-8. */
export async function digestText(text: string): Promise<Digests> {
  return digestBytes(new TextEncoder().encode(text));
}

/** What a user-pasted expected digest turned out to be. */
export type Expected =
  | { readonly kind: 'empty' }
  | { readonly kind: 'invalid' }
  | { readonly kind: 'hex'; readonly hex: string };

const HEX_LENGTHS = new Set(Object.values(DIGEST_BYTES).map((bytes) => bytes * 2));

/** Reads a pasted checksum: hexadecimal in any case, with spaces, colons or dashes between bytes allowed. */
export function parseExpected(text: string): Expected {
  const trimmed = text.trim();
  if (trimmed === '') {
    return { kind: 'empty' };
  }
  const hex = trimmed.replace(/[\s:-]/g, '').toLowerCase();
  if (!/^[0-9a-f]+$/.test(hex) || !HEX_LENGTHS.has(hex.length)) {
    return { kind: 'invalid' };
  }
  return { kind: 'hex', hex };
}

/** The algorithms whose digest equals `hex` (usually none or one). */
export function matchingAlgorithms(digests: Digests, hex: string): HashAlgorithm[] {
  return ALGORITHMS.filter((algorithm) => digests[algorithm] === hex);
}
