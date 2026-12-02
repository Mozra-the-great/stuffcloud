<script lang="ts">
  import { CODE_ART, Mascot } from '@mozra-the-great/kern';
  import type { StickerName } from '@stuffcloud/tools';
  import { stickerArt, stickerScale, stickerUrl } from './stickers.ts';

  interface Props {
    name: StickerName;
    /** Wanted height in CSS pixels; the art is drawn at the whole-number scale that comes closest. */
    size?: number;
  }

  let { name, size = 48 }: Props = $props();

  const art = $derived(stickerArt(name));
  const scale = $derived(stickerScale(size, CODE_ART[art].rows));
</script>

<!--
  A decorative pixel sticker: kern's Mascot with code art, still (a sticker does not bob). The pixel
  grid is kern's (`CODE_ART`) and so is the SVG file (`assets/code/tool-stickers`, emitted by the build
  as a file of our own origin, ADR 0014), and every art pixel is a whole number of CSS pixels, so the
  edges stay crisp. Decorative: the tool's name sits right next to it. kern's own `Sticker` is not used:
  even in kern 0.16.1 (kern#208) it is a chunk of its own with the sticker names and grids that every
  tool page would download through `ToolFrame` (about 1.2 to 1.4 KiB gzip per tool, 11 tool budgets
  over in the unit-test build), while `Mascot` and `CODE_ART` are already part of the shell.
-->
<Mascot name={art} src={stickerUrl(name)} {scale} animated={false} />
