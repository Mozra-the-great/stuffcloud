<script lang="ts">
  import { drawThumb } from './thumb-draw.ts';
  import type { ThumbBitmap } from './types.ts';

  interface Props {
    /** The page picture; `undefined` while it is being drawn (or when it could not be). */
    bitmap: ThumbBitmap | undefined;
    /** Clockwise degrees the visitor turned the page by. */
    turn?: number;
  }

  let { bitmap, turn = 0 }: Props = $props();

  let canvas: HTMLCanvasElement | undefined = $state();

  $effect(() => {
    if (canvas === undefined) {
      return;
    }
    if (bitmap === undefined) {
      // No picture (any more): an empty canvas shows only the placeholder's background.
      canvas.width = 0;
      canvas.height = 0;
    } else {
      drawThumb(canvas, bitmap, turn);
    }
  });
</script>

<!--
  The picture of one page: a pdf.js bitmap on a canvas, which kern's SelectGrid only shows (app-local, ADR 0014).
  It is decorative (the page's name is on the option that holds it), so it is hidden from assistive tech.
  The placeholder and the picture are the same element on purpose: the pictures arrive while the page is
  already in use, and a browser fires no `click` when the element under the pointer is replaced between
  press and release, so swapping elements here would lose the visitor's click on the page (#325).
-->
<canvas bind:this={canvas} class:blank={bitmap === undefined} aria-hidden="true"></canvas>

<style>
  canvas {
    display: block;
    max-width: 100%;
    max-height: 100%;
    width: auto;
    height: auto;
    background: #fff;
  }

  .blank {
    width: 70%;
    aspect-ratio: 210 / 297;
    background: var(--k-line);
  }

  @media (forced-colors: active) {
    .blank {
      border: 1px solid CanvasText;
    }
  }
</style>
