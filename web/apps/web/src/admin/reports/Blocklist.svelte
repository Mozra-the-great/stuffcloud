<script lang="ts">
  import { Button, Input, Select, Table, Textarea } from '@mozra-the-great/kern';
  import Ask from '../../account/desk/Ask.svelte';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type ReportsKey } from '../../i18n/pages/reports.ts';
  import type { FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import { MAX_NOTE, type Start } from '../reports.ts';
  import {
    addEntry,
    ENTRY_KINDS,
    readBlocklist,
    removeEntry,
    type Entry,
    type EntryKind,
    type KindCount,
  } from './blocklist.ts';
  import Turn from './Turn.svelte';

  /** What nobody can publish on this server (#55, ADR 0084). */
  type Props = Pick<AdminPageProps, 'session' | 'onsignedout' | 'onforbidden'>;

  let { session, onsignedout, onforbidden }: Props = $props();

  const KIND_TEXTS: Readonly<Record<EntryKind, ReportsKey>> = {
    sha256: 'blocklist.kind.sha256',
    path: 'blocklist.kind.path',
    text: 'blocklist.kind.text',
  };
  const COUNT_TEXTS = {
    sha256: 'blocklist.hashes',
    path: 'blocklist.paths',
    text: 'blocklist.texts',
  } as const satisfies Readonly<Record<EntryKind, ReportsKey>>;

  const uid = $props.id();
  /** The entry that is about to be removed. */
  let asked = $state.raw<Entry | undefined>();
  let shown = $state('');
  let starts = $state.raw<readonly number[]>([]);
  let next = $state<Start>();
  let counts = $state.raw<readonly KindCount[]>([]);
  let kind = $state<string>('text');
  let value = $state('');
  let reason = $state('');
  let errors = $state.raw<FieldErrors>({});

  const kindOf = (text: string): EntryKind | undefined => ENTRY_KINDS.find((one) => one === text);

  const desk = new Desk<Entry>(
    async () => {
      const found = await readBlocklist(session, starts.at(-1), kindOf(shown));
      if (found.kind === 'read') {
        ({ next, counts } = found);
      }
      return found;
    },
    () => ({ onsignedout, onforbidden }),
  );

  const countText = (of: EntryKind): string => {
    const { count = 0, most = 0 } = counts.find((one) => one.kind === of) ?? {};
    return t(COUNT_TEXTS[of], { count: i18n.number(count), most: i18n.number(most) });
  };

  async function ask(entry: Entry | undefined): Promise<void> {
    asked = entry;
    await desk.arrive();
  }

  async function turn(to: readonly number[]): Promise<void> {
    desk.clear();
    starts = to;
    await desk.load();
    await desk.arrive();
  }

  function check(): string | undefined {
    desk.clear();
    if (value.trim() === '') {
      errors = { value: (): string => t('blocklist.valueMissing') };
      return 'value';
    }
    if (reason.trim() === '' || [...reason].length > MAX_NOTE) {
      errors = { reason: wrongReason };
      return 'reason';
    }
    errors = {};
    return undefined;
  }

  const wrongReason = (): string => t('blocklist.reasonWrong', { max: MAX_NOTE });

  async function add(): Promise<string | undefined> {
    const entry = `${kind}:${value.trim()}`;
    const answer = await addEntry(session, entry, reason);
    if (desk.closed()) {
      return undefined;
    }
    if (answer.kind === 'done') {
      value = '';
      reason = '';
      await desk.load();
      desk.result = (): string => t('blocklist.added', { entry });
      return undefined;
    }
    if (answer.kind === 'no-entry' || answer.kind === 'changed') {
      const key = answer.kind === 'changed' ? 'blocklist.there' : 'blocklist.valueWrong';
      errors = { value: (): string => t(key) };
      return 'value';
    }
    if (answer.kind === 'fields') {
      errors = { reason: wrongReason };
      return 'reason';
    }
    await desk.stop(answer, {
      limit: () => t('blocklist.full'),
      unreachable: () => t('reports.unsure'),
    });
    return undefined;
  }

  async function remove(entry: Entry): Promise<void> {
    const answer = await removeEntry(session, entry);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await desk.load();
      desk.result = (): string => t('blocklist.removed', { entry: entry.entry });
    } else {
      await desk.stop(answer, { unreachable: () => t('reports.unsure') });
    }
    await ask(undefined);
  }

  /** An entry without its kind, which has a column of its own. */
  const valueOf = (entry: string): string => entry.slice(entry.indexOf(':') + 1);
  function kindText(entry: string): string {
    const found = kindOf(entry.slice(0, Math.max(entry.indexOf(':'), 0)));
    return found === undefined ? '' : t(KIND_TEXTS[found]);
  }
</script>

<DeskFrame {desk}>
  {#snippet children(items: readonly Entry[])}
    {#if asked !== undefined}
      {@const entry = asked}
      <Ask
        {desk}
        title={t('blocklist.askRemove', { entry: entry.entry })}
        what={t('blocklist.whatRemove')}
        action={t('blocklist.remove')}
        onconfirm={() => remove(entry)}
        oncancel={() => void ask(undefined)}
      />
    {:else}
      <Step
        {desk}
        title={starts.length === 0
          ? t('reports.blocklist')
          : t('blocklist.page', { page: starts.length + 1 })}
      >
        <p>{t('blocklist.what')}</p>
        <p>
          {t('blocklist.counts', {
            hashes: countText('sha256'),
            paths: countText('path'),
            texts: countText('text'),
          })}
        </p>
        <div class="narrow">
          <Select
            label={t('blocklist.show')}
            name="shown"
            options={[
              { value: '', label: t('blocklist.all') },
              ...ENTRY_KINDS.map((one) => ({ value: one, label: t(KIND_TEXTS[one]) })),
            ]}
            bind:value={
              () => shown,
              (to: string) => {
                shown = to;
                starts = [];
                desk.clear();
                void desk.load();
              }
            }
          />
        </div>
        <Table
          stack
          caption={t('reports.blocklist')}
          captionHidden
          empty={t('blocklist.empty')}
          columns={[
            { key: 'value', label: t('blocklist.entry'), rowHeader: true },
            { key: 'kind', label: t('blocklist.kind') },
            { key: 'reason', label: t('blocklist.reason') },
            { key: 'from', label: t('blocklist.from') },
            { key: 'entry', label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((entry) => ({
            value: valueOf(entry.entry),
            kind: kindText(entry.entry),
            reason: entry.reason,
            from:
              entry.site === undefined
                ? t('blocklist.byHand')
                : t('blocklist.fromSite', { id: String(entry.site) }),
            entry,
          }))}
        >
          {#snippet cell({ row, column, value: text })}
            {#if column.key === 'entry'}
              {@const entry: Entry = row.entry}
              <Button
                variant="secondary"
                size="sm"
                disabled={desk.working}
                aria-label={t('blocklist.removeOne', { entry: entry.entry })}
                onclick={() => {
                  desk.clear();
                  void ask(entry);
                }}
              >
                {t('blocklist.remove')}
              </Button>
            {:else}
              <span class="long">{text}</span>
            {/if}
          {/snippet}
        </Table>
        <Turn {desk} {starts} {next} onturn={turn} />
        <h2 id="{uid}-new">{t('blocklist.new')}</h2>
        <p>{t('blocklist.newWhat')}</p>
        <AccountForm
          labelledby="{uid}-new"
          submit={t('blocklist.add')}
          working={t('factor.working')}
          {check}
          send={add}
        >
          <Select
            label={t('blocklist.kind')}
            name="kind"
            options={ENTRY_KINDS.map((one) => ({ value: one, label: t(KIND_TEXTS[one]) }))}
            bind:value={kind}
          />
          <Input
            keepHint
            label={t('blocklist.value')}
            hint={t('blocklist.valueHint')}
            name="value"
            autocomplete="off"
            autocapitalize="none"
            spellcheck={false}
            error={errors['value']?.() ?? ''}
            oninput={() => {
              errors = { ...errors, value: undefined };
            }}
            bind:value
          />
          <Textarea
            keepHint
            label={t('blocklist.reason')}
            hint={t('reports.banReasonHint', { max: MAX_NOTE })}
            name="reason"
            rows={2}
            error={errors['reason']?.() ?? ''}
            oninput={() => {
              errors = { ...errors, reason: undefined };
            }}
            bind:value={reason}
          />
        </AccountForm>
      </Step>
    {/if}
  {/snippet}
</DeskFrame>

<style>
  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  .narrow {
    max-width: var(--k-width-form);
  }

  .long {
    overflow-wrap: anywhere;
  }
</style>
