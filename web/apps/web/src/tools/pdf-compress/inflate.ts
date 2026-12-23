import { decodePDFRawStream, type PDFRawStream } from 'pdf-lib';

/** A stream inflates to more than its picture can need (a decompression bomb, or a broken file). */
export class TooMuchDataError extends Error {
  constructor() {
    super('the stream holds more than the picture needs');
    this.name = 'TooMuchDataError';
  }
}

/** The part of pdf-lib's decoders that makes room for what they write. */
interface Growing {
  ensureBuffer: (size: number) => Uint8Array;
}

/**
 * What the stream holds once its Flate coding is undone, as long as that is about `limit` bytes:
 * the decoder is stopped when it asks for a buffer larger than that, so a few kilobytes that
 * inflate to gigabytes never do. (The buffer doubles as it grows, so a little more may get through;
 * the callers check the exact length.) With a `length` only that many bytes from the start are read.
 */
export function inflate(stream: PDFRawStream, limit: number, length = 0): Uint8Array {
  const decoder = decodePDFRawStream(stream);
  const growing = decoder as unknown as Growing;
  const grow = growing.ensureBuffer.bind(decoder);
  growing.ensureBuffer = (size) => {
    if (size > limit) {
      throw new TooMuchDataError();
    }
    return grow(size);
  };
  // A length of 0 is all of it. (Only the decoder of a JPEG would answer with clamped bytes.)
  return decoder.getBytes(length) as Uint8Array;
}
