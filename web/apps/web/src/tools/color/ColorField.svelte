<script lang="ts">
  import { ColorPicker, Input } from '@mozra-the-great/kern';
  import { t } from '../../i18n/tools/color.ts';
  import type { ColorEntry } from './color-entry.svelte.ts';
  import { formatHex, rgbFromPicker } from './color.ts';
  import { ERROR_KEYS } from './messages.ts';

  interface Props {
    entry: ColorEntry;
    /** Label of the text field. */
    label: string;
    /** Accessible name of the colour picker button and its panel. */
    pickerLabel: string;
    hint?: string;
    /** Called when the visitor has finished a change (Enter, leaving the field, a colour chosen in the picker). */
    oncommit?: () => void;
  }

  let { entry, label, pickerLabel, hint, oncommit }: Props = $props();

  const result = $derived(entry.result);
  const error = $derived(result.ok ? undefined : t(ERROR_KEYS[result.error]));

  /** kern commits `#rrggbb` once the visitor has settled on a colour. */
  function pick(value: string): void {
    entry.setRgb(rgbFromPicker(value));
    oncommit?.();
  }
</script>

<div class="color-field">
  <div class="text">
    <Input
      keepHint
      {label}
      bind:value={entry.text}
      hint={hint ?? ''}
      error={error ?? ''}
      announce={false}
      spellcheck={false}
      autocomplete="off"
      autocapitalize="off"
      onchange={() => oncommit?.()}
    />
  </div>
  <div class="picker">
    <!-- Only the swatch button and the panel: the text field next to it is ours (it reads every notation). -->
    <ColorPicker
      field={false}
      value={formatHex(entry.rgb)}
      {pickerLabel}
      areaLabel={t('color.picker.area')}
      areaText={t('color.picker.areaText')}
      hueLabel={t('color.picker.hue')}
      onchange={pick}
    />
  </div>
</div>

<style>
  .color-field {
    display: flex;
    align-items: flex-start;
    gap: var(--k-space-3);
  }

  .text {
    flex: 1;
    min-width: 0;
  }

  /* Level with the text field: its label sits above it (about 28 px with the gap). */
  .picker {
    flex: none;
    margin-top: 28px;
  }
</style>
