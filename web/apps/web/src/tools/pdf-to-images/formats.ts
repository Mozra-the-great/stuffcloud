export type ImageFormat = 'png' | 'jpeg' | 'webp';

export const IMAGE_FORMATS: readonly ImageFormat[] = ['png', 'jpeg', 'webp'];

interface FormatInfo {
  readonly mime: string;
  readonly extension: string;
  /** Whether the file size follows a quality setting. */
  readonly lossy: boolean;
}

export const FORMAT_INFO: Readonly<Record<ImageFormat, FormatInfo>> = {
  png: { mime: 'image/png', extension: 'png', lossy: false },
  jpeg: { mime: 'image/jpeg', extension: 'jpg', lossy: true },
  webp: { mime: 'image/webp', extension: 'webp', lossy: true },
};

export const DEFAULT_QUALITY = 90;
