import { FormatUnsupportedError } from './codec.ts';
import { ImageTooLargeError } from './limits.ts';

/** Why a picture could not be read, changed or saved: the failures every image tool has. */
export type ImageIssue =
  /** Not an image the tool reads, damaged, or a kind of file no browser decodes. */
  | 'unsupported'
  /** A file over the size limit. */
  | 'too-large'
  /** More pixels than the memory guard allows. */
  | 'too-many-pixels'
  | 'out-of-memory'
  /** The browser cannot save the chosen format. */
  | 'format-unsupported'
  /** The browser could not decode or save it. */
  | 'failed';

/** The memory errors of the browsers: V8 ("Array buffer allocation failed"), SpiderMonkey ("allocation size overflow"), WebAssembly ("Memory.grow"). */
const MEMORY_ERROR = /alloc|memory|array length|buffer length/i;

/** What a failure of decoding, changing or saving is called to the visitor. */
export function imageIssueOf(error: unknown): ImageIssue {
  if (error instanceof ImageTooLargeError) {
    return 'too-many-pixels';
  }
  if (error instanceof FormatUnsupportedError) {
    return 'format-unsupported';
  }
  return error instanceof RangeError && MEMORY_ERROR.test(error.message)
    ? 'out-of-memory'
    : 'failed';
}
