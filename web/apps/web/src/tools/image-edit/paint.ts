import type { Raster } from '../../images/raster.ts';

/**
 * Paints `raster` on `canvas`, which gets the size of the picture. Does nothing when the browser
 * gives no 2D context (the canvas stays empty; the page's text says what the picture is).
 */
export function paintRaster(canvas: HTMLCanvasElement, raster: Raster): void {
  canvas.width = raster.width;
  canvas.height = raster.height;
  const context = canvas.getContext('2d');
  if (context === null) {
    return;
  }
  context.putImageData(new ImageData(raster.data, raster.width, raster.height), 0, 0);
}
