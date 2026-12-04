<script lang="ts">
  import { CODE_ART, Sticker as KernSticker } from '@mozra-the-great/kern';
  import type { StickerName } from '@stuffcloud/tools';
  import { stickerArt, stickerScale, stickerUrl } from './stickers.ts';

  interface Props {
    name: StickerName;
    /** Wanted height in CSS pixels; the art is drawn at the whole-number scale that comes closest. */
    size?: number;
  }

  let { name, size = 48 }: Props = $props();

  const scale = $derived(stickerScale(size, CODE_ART[stickerArt(name)].rows));
</script>

<!--
  A decorative pixel sticker: kern's `Sticker` on the stage (`stage`: the `--k-bg-stage` panel and the
  theme's outline around the silhouette; SF27, the tool tiles and the tool page's header). Still (a
  sticker does not bob) and every art pixel is a whole number of CSS pixels, so the edges stay crisp.
  The pixel grid is kern's (`CODE_ART`, already part of the shell) and so is the SVG file
  (`assets/code/tool-stickers`, emitted by the build as a file of our own origin, ADR 0014). Decorative:
  the tool's name sits right next to it.
-->
<KernSticker {name} src={stickerUrl(name)} {scale} stage />
