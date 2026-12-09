/**
 * What one "edit images" job may take on (memory guard, ADR 0019). The pixel limits of a single
 * picture are in `src/images/limits.ts`; these are the limits of a whole job. Every picture is
 * decoded, changed and saved in a worker, and its result stays in memory until the visitor saves it.
 */

const MIB = 1024 * 1024;

/** Pictures in one job (one result each; the ZIP holds at most 1000 entries like the other tools'). */
export const MAX_FILES = 100;

/** One file the visitor adds. */
export const MAX_FILE_BYTES = 128 * MIB;

/** All files together. */
export const MAX_TOTAL_BYTES = 512 * MIB;

/** All results of a job together. */
export const MAX_OUTPUT_BYTES = 1024 * MIB;

/** The longest side of the picture shown while the visitor chooses a crop. */
export const PREVIEW_SIDE = 1024;

/** The most of a file the worker reads to find out what it is: a JPEG with a large profile or thumbnail has a long header. */
export const HEADER_BYTES = 4 * MIB;

/** The largest enlargement in percent. */
export const MAX_PERCENT = 1000;

/** Whether `bytes` (all files of the job together) fit within the memory guard. */
export function fitsTotalBytes(bytes: number): boolean {
  return bytes <= MAX_TOTAL_BYTES;
}
