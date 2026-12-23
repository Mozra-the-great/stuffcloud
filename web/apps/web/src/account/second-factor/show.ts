import { encodeMatrix } from '../../tools/qr/matrix.ts';
import { buildScene, type Scene } from '../../tools/qr/scene.ts';

/**
 * The modules of the QR code, made with the code of the QR tool; `undefined` when the text does not fit (the
 * secret can be typed). The page draws them itself: the code is a part of the document and goes with it.
 */
export function qrScene(uri: string): Scene | undefined {
  const encoded = encodeMatrix(uri, 'M');
  return encoded.ok ? buildScene(encoded.matrix, 'raw') : undefined;
}

/** The secret in groups of four, as people read and type it; the apps skip the spaces. */
export function grouped(secret: string): string {
  return secret.replace(/(.{4})(?=.)/g, '$1 ');
}

/** The text file of the recovery codes: whose they are, then one code per line. */
export function codesFile(title: string, codes: readonly string[]): string {
  return [title, '', ...codes, ''].join('\n');
}
