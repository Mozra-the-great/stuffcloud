/**
 * The three strengths of the compressor (ADR 0022). Each is a target resolution for the pictures,
 * the JPEG quality they are saved with and the lowest PSNR (in decibels, against the picture at the
 * same size before it was saved) a re-encoded picture may have: below that the original stays.
 * `dpi` is dots per inch of the picture on the page; a picture that has fewer is not shrunk.
 */

export const PRESET_IDS = ['low', 'medium', 'high'] as const;

export type PresetId = (typeof PRESET_IDS)[number];

export interface Preset {
  /** The resolution pictures are shrunk to when they have more than `dpi * SHRINK_MARGIN`. */
  readonly dpi: number;
  /** JPEG quality, 1 to 100. */
  readonly quality: number;
  /** A saved picture below this PSNR is thrown away and the original kept. */
  readonly minPsnr: number;
  /** A saved picture must be at most this share of the old one to be used: a gain of a few percent is not worth a generation of loss. */
  readonly maxShare: number;
}

export const PRESETS: Readonly<Record<PresetId, Preset>> = {
  low: { dpi: 220, quality: 85, minPsnr: 34, maxShare: 0.9 },
  medium: { dpi: 150, quality: 75, minPsnr: 30, maxShare: 0.9 },
  high: { dpi: 100, quality: 60, minPsnr: 26, maxShare: 0.9 },
};

/** A picture is shrunk only when it has this many times the target resolution (shrinking 160 dpi to 150 dpi loses detail for no gain). */
export const SHRINK_MARGIN = 1.15;

/** The preset the tool starts with. */
export const DEFAULT_PRESET: PresetId = 'medium';

/** Whether `value` is the name of a preset. */
export function isPresetId(value: unknown): value is PresetId {
  return (PRESET_IDS as readonly unknown[]).includes(value);
}
