/**
 * What the pixel-art filter lets the visitor choose (ADR 0024). The picture limits (50 MP, 16384
 * pixels a side, file sizes) are those of all image tools (`src/images/limits.ts`, ADR 0019).
 */

/** The fewest and the most cells across the grid. */
export const MIN_COLUMNS = 2;
export const MAX_COLUMNS = 512;
export const DEFAULT_COLUMNS = 64;

/** The palette sizes the page offers; 0 keeps every colour. */
export const COLOUR_LIMITS: readonly number[] = [0, 2, 4, 8, 16, 32, 64, 128, 256];
export const DEFAULT_COLOURS = 16;

export const DITHERS = ['none', 'ordered', 'diffusion'] as const;
export type Dither = (typeof DITHERS)[number];
export const DEFAULT_DITHER: Dither = 'none';

/** How large a result is: each cell as a block of this many pixels, or as large as the picture was. */
export const SCALES = [1, 2, 4, 8, 16, 'original'] as const;
export type Scale = (typeof SCALES)[number];
export const DEFAULT_SCALE: Scale = 'original';

/** The longest side of the picture the page draws as the preview. */
export const PREVIEW_CELLS_SIDE = 1024;

/** A cell that is less opaque than this (0 to 255) becomes transparent, any other becomes opaque. */
export const ALPHA_CUTOFF = 128;
