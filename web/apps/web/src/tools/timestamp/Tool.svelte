<script lang="ts">
  import { Input, Select, Button, StatusMessage, Table, type Column } from '@mozra-the-great/kern';
  import { i18n } from '../../i18n/index.ts';
  import { t, type MessageKey } from '../../i18n/tools/timestamp.ts';
  import CopyButton from '../../app/CopyButton.svelte';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { listTimeZones } from '../cron/time-zone.ts';
  import { relativeTime } from './relative.ts';
  import {
    MAX_INPUT_LENGTH,
    browserTimeZone,
    formatInstant,
    parseInstant,
    type EpochUnit,
    type ParseErrorCode,
  } from './timestamp.ts';

  const ERROR_KEYS: Readonly<Record<ParseErrorCode, MessageKey>> = {
    empty: 'timestamp.error.empty',
    'too-long': 'timestamp.error.tooLong',
    format: 'timestamp.error.format',
    range: 'timestamp.error.range',
    date: 'timestamp.error.date',
    time: 'timestamp.error.time',
    offset: 'timestamp.error.offset',
    gap: 'timestamp.error.gap',
  };

  let input = $state(String(Math.floor(Date.now() / 1000)));
  let unit = $state<EpochUnit>('auto');
  let timeZone = $state(browserTimeZone());
  let status = $state('');

  const zoneOptions = listTimeZones().map((name) => ({ value: name, label: name }));
  const unitOptions = $derived([
    { value: 'auto', label: t('timestamp.unit.auto') },
    { value: 'seconds', label: t('timestamp.unit.seconds') },
    { value: 'milliseconds', label: t('timestamp.unit.milliseconds') },
  ]);

  const parsed = $derived(parseInstant(input, unit, timeZone));
  const problem = $derived(
    parsed.ok ? '' : t(ERROR_KEYS[parsed.error], { max: MAX_INPUT_LENGTH, zone: timeZone }),
  );
  const formats = $derived(parsed.ok ? formatInstant(parsed.ms, timeZone, i18n.locale) : undefined);
  const relative = $derived(parsed.ok ? relativeTime(parsed.ms - Date.now(), i18n.locale) : '');

  const note = $derived.by((): string => {
    if (!parsed.ok) {
      return '';
    }
    if (parsed.kind === 'iso') {
      return parsed.ambiguous ? t('timestamp.note.ambiguous', { zone: timeZone }) : '';
    }
    if (unit !== 'auto') {
      return '';
    }
    return t(parsed.kind === 'seconds' ? 'timestamp.note.seconds' : 'timestamp.note.milliseconds');
  });

  interface Row extends Record<string, unknown> {
    label: string;
    value: string;
    copy: string;
  }
  const columns: readonly Column<Row>[] = $derived([
    { key: 'label', label: t('timestamp.col.format'), rowHeader: true },
    { key: 'value', label: t('timestamp.col.value'), mono: true },
    { key: 'copy', label: t('timestamp.col.copy'), labelHidden: true },
  ]);

  const rows = $derived.by((): Row[] => {
    if (formats === undefined) {
      return [];
    }
    const list: { label: string; value: string; copy: string }[] = [
      {
        label: t('timestamp.row.seconds'),
        value: formats.seconds,
        copy: t('timestamp.copy.seconds'),
      },
      {
        label: t('timestamp.row.milliseconds'),
        value: formats.milliseconds,
        copy: t('timestamp.copy.milliseconds'),
      },
      { label: t('timestamp.row.isoUtc'), value: formats.isoUtc, copy: t('timestamp.copy.isoUtc') },
    ];
    if (formats.isoZone !== undefined) {
      list.push({
        label: t('timestamp.row.isoZone', { zone: timeZone }),
        value: formats.isoZone,
        copy: t('timestamp.copy.isoZone'),
      });
    }
    if (formats.local !== undefined) {
      list.push({
        label: t('timestamp.row.local', { zone: timeZone }),
        value: formats.local,
        copy: t('timestamp.copy.local'),
      });
    }
    list.push({
      label: t('timestamp.row.http'),
      value: formats.http,
      copy: t('timestamp.copy.http'),
    });
    return list;
  });

  function announce(): void {
    status =
      formats === undefined ? problem : t('timestamp.announce', { iso: formats.isoUtc, relative });
  }

  function useNow(): void {
    const now = Date.now();
    input = unit === 'milliseconds' ? String(now) : String(Math.floor(now / 1000));
    status = t('timestamp.announce.now');
  }
</script>

{#snippet copyCell(cell: { row: Row; column: Column<Row>; value: unknown })}
  {#if cell.column.key === 'copy'}
    <CopyButton text={cell.row.value} label={cell.row.copy} value={cell.row.value} />
  {:else}
    {cell.value}
  {/if}
{/snippet}

<ToolFrame id="timestamp">
  <div class="tool">
    <section class="block">
      <Input
        keepHint
        label={t('timestamp.input')}
        hint={t('timestamp.inputHint')}
        bind:value={input}
        error={problem}
        announce={false}
        autocomplete="off"
        autocapitalize="off"
        spellcheck={false}
        onchange={announce}
      />
      <div class="grid">
        <Select
          label={t('timestamp.unit')}
          options={unitOptions}
          bind:value={unit}
          onchange={announce}
        />
        <Select
          label={t('timestamp.timeZone')}
          options={zoneOptions}
          bind:value={timeZone}
          onchange={announce}
        />
      </div>
      <div>
        <Button variant="secondary" onclick={useNow}>{t('timestamp.now')}</Button>
      </div>
      <StatusMessage data-tool-status tone="ok" message={status} />
    </section>

    {#if formats !== undefined}
      <section class="block">
        <h2 class="heading">{t('timestamp.results')}</h2>
        <p class="relative">{relative}</p>
        {#if note !== ''}
          <p class="note">{note}</p>
        {/if}
        <Table
          {columns}
          {rows}
          caption={t('timestamp.results.caption')}
          captionHidden
          cell={copyCell}
        />
      </section>
    {/if}
  </div>
</ToolFrame>

<style>
  .tool {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-8);
  }

  .block {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    max-width: var(--k-width-content);
  }

  .heading {
    margin: 0;
    font-size: 22px;
    font-weight: 500;
    letter-spacing: -0.4px;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: var(--k-space-5);
  }

  .relative {
    margin: 0;
    font: 500 22px/1.4 var(--k-font-mono);
  }

  .note {
    margin: 0;
    font: 13px var(--k-font-mono);
    color: var(--k-fg-muted);
  }
</style>
