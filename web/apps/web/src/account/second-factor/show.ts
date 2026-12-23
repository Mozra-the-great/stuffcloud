import { encodeMatrix } from '../../tools/qr/matrix.ts';
import { toSvg } from '../../tools/qr/render.ts';
import { buildScene } from '../../tools/qr/scene.ts';

/**
 * The QR code as the address of a picture, made with the code of the QR tool; `undefined` when the text does
 * not fit (the secret can be typed). A `data:` address: it is in the page only and goes when the page goes.
 */
export function qrPicture(uri: string): string | undefined {
  const encoded = encodeMatrix(uri, 'M');
  return encoded.ok
    ? `data:image/svg+xml,${encodeURIComponent(toSvg(buildScene(encoded.matrix, 'raw')))}`
    : undefined;
}

/** The secret in groups of four, as people read and type it; the apps skip the spaces. */
export function grouped(secret: string): string {
  return secret.replace(/(.{4})(?=.)/g, '$1 ');
}

/** The text file of the recovery codes: whose they are, then one code per line. */
export function codesFile(title: string, codes: readonly string[]): string {
  return [title, '', ...codes, ''].join('\n');
}
