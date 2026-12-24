<script lang="ts">
  import { Button, Input, Select, StatusMessage, Table } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import type { ListResult } from '../../account/desk/lists.ts';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type AuditKey } from '../../i18n/pages/audit.ts';
  import {
    ACTION_TEXTS,
    actionText,
    CATEGORIES,
    categoryText,
    choices,
    findAccount,
    isFilterText,
    KIND_TEXTS,
    lookFor,
    namedFilters,
    NO_AUDIT_FILTER,
    NO_TRAIL,
    NOBODY,
    objectText,
    timeIn,
    whoText,
    type AuditFilter,
    type AuditRow,
    type Trail,
  } from '../audit.ts';
  import Finder from '../Finder.svelte';
  import type { AdminPageProps } from '../pages.ts';
  import { isLogin } from '../resources.ts';

  /** The audit log: what happened, newest first, and finding it (ADR 0035). */
  let { session, onsignedout, onforbidden }: AdminPageProps = $props();

  /** The filter the rows were found with; the form may already say something else. */
  let filter = $state.raw<AuditFilter>(NO_AUDIT_FILTER);
  /** The account of that filter, as it was typed. */
  let named = $state('');
  /** Whether the form is open. */
  let finding = $state(false);
  let next = $state<number | undefined>();
  /** The server is still looking, after an answer that was not enough. */
  let searching = $state(false);
  let stopped = $state(false);
  /** From the press of a button until the search has ended. */
  let busy = $state(false);
  /** The search that runs, so that a new one waits for its end. */
  let running: Promise<unknown> = Promise.resolve();

  const desk = new Desk<AuditRow>(
    async () => {
      const search = look(NO_TRAIL);
      running = search;
      return search;
    },
    () => ({ onsignedout, onforbidden }),
  );

  let who = $state<'' | 'one' | typeof NOBODY>('');
  let account = $state('');
  let action = $state('');
  let kind = $state('');
  let key = $state('');
  let category = $state('');
  let from = $state('');
  let until = $state('');
  let errors = $state.raw<Readonly<Record<string, AuditKey | undefined>>>({});
  let box: HTMLElement | undefined = $state();

  const errorOf = (name: string): string => {
    const error = errors[name];
    return error === undefined ? '' : t(error);
  };
  const edited = (name: string): void => {
    errors = { ...errors, [name]: undefined };
  };

  /** Read by a call: the visitor changes it while a search is awaited, which the type checker cannot see. */
  const isStopped = (): boolean => stopped;

  /** Looks for more rows behind `trail`, and shows what it finds on the way. */
  async function look(trail: Trail): Promise<ListResult<AuditRow>> {
    stopped = false;
    const { trail: found, refusal } = await lookFor(session, filter, trail, (so) => {
      if (desk.closed() || stopped) {
        return false;
      }
      searching = true;
      next = so.next;
      desk.items = so.rows;
      return true;
    });
    searching = false;
    if (desk.closed()) {
      return { kind: 'read', items: [] };
    }
    if (refusal !== undefined) {
      if (found.next === undefined) {
        // Not one answer: there is nothing to show.
        return refusal;
      }
      await desk.stop(refusal, {});
    }
    next = found.next;
    return { kind: 'read', items: found.rows };
  }

  const isAccount = (text: string): boolean => text.includes(':') && isFilterText(text);

  /** A date and time that is not complete reads as nothing; the browser knows better. */
  function isHalf(name: string): boolean {
    return box?.querySelector<HTMLInputElement>(`[name="${name}"]`)?.validity.badInput === true;
  }

  function check(): string | undefined {
    const name = account.trim();
    const [start, end] = [timeIn(from), timeIn(until)];
    const wrong = {
      from: start === false || isHalf('from'),
      until: end === false || isHalf('until'),
    };
    errors = {
      ...(who === 'one' && !isLogin(name) && !isAccount(name)
        ? { account: 'audit.accountMissing' }
        : {}),
      ...(isFilterText(key.trim()) ? {} : { key: 'audit.keyInvalid' }),
      ...(wrong.from ? { from: 'audit.timeInvalid' } : {}),
      ...(wrong.until ? { until: 'audit.timeInvalid' } : {}),
      ...(start instanceof Date && end instanceof Date && end <= start
        ? { until: 'audit.timeOrder' }
        : {}),
    };
    return Object.keys(errors)[0];
  }

  /** The actor of the filter; `undefined` when there is no such account or nobody knows. */
  async function actorOf(): Promise<string | undefined> {
    const name = account.trim();
    if (who !== 'one') {
      return who;
    }
    if (isAccount(name)) {
      return name;
    }
    const found = await findAccount(session, name);
    if (desk.closed()) {
      return undefined;
    }
    if (found.kind === 'found') {
      return `user:${String(found.id)}`;
    }
    if (found.kind === 'gone') {
      errors = { account: 'audit.accountUnknown' };
    } else {
      await desk.stop(found, {});
    }
    return undefined;
  }

  /** A time of the form, after `check`. */
  function dateOf(text: string): Date | undefined {
    const time = timeIn(text);
    return time === false ? undefined : time;
  }

  async function find(): Promise<string | undefined> {
    stopped = true;
    await running;
    desk.clear();
    busy = true;
    const actor = await actorOf();
    if (actor === undefined) {
      busy = false;
      return Object.keys(errors)[0];
    }
    named = account.trim();
    filter = {
      actor,
      action,
      kind,
      key: key.trim(),
      category,
      from: dateOf(from),
      until: dateOf(until),
    };
    const shown = await desk.load();
    busy = false;
    if (shown && desk.notice === undefined) {
      desk.result = () => t('audit.found', { count: desk.items?.length ?? 0 });
      finding = false;
      // Who stopped the search is on its button, which goes on with it.
      if (!isStopped()) {
        await desk.arrive();
      }
    }
    return undefined;
  }

  /** Goes on behind the last row; the ones that are there stay. */
  async function older(items: readonly AuditRow[]): Promise<void> {
    desk.clear();
    busy = true;
    const search = look({ rows: items, next });
    running = search;
    const found = await search;
    busy = false;
    if (desk.closed() || found.kind !== 'read') {
      return;
    }
    desk.items = found.items;
    const count = found.items.length - items.length;
    if (desk.notice === undefined) {
      desk.result = () => t('audit.more', { count });
    }
    await tick();
    if (document.activeElement === document.body) {
      // The button went with the last entry.
      desk.heading?.focus();
    }
  }

  const timeText = (at: Date): string =>
    i18n.date(at, { dateStyle: 'medium', timeStyle: 'medium' });
</script>

<div bind:this={box}>
  <DeskFrame {desk}>
    {#snippet children(items: readonly AuditRow[])}
      <Step {desk} title={t('audit.entries')}>
        <Finder
          label={t('audit.find')}
          filters={namedFilters(filter, named)}
          bind:open={finding}
          {check}
          send={find}
        >
          <Select
            keepHint
            label={t('audit.who')}
            hint={t('audit.nobodyHint')}
            name="who"
            options={[
              { value: '', label: t('audit.anyone') },
              { value: 'one', label: t('audit.one') },
              { value: NOBODY, label: t('audit.nobody') },
            ]}
            bind:value={who}
          />
          {#if who === 'one'}
            <Input
              keepHint
              label={t('audit.account')}
              hint={t('audit.accountHint')}
              name="account"
              autocomplete="off"
              autocapitalize="none"
              spellcheck="false"
              error={errorOf('account')}
              oninput={() => {
                edited('account');
              }}
              bind:value={account}
            />
          {/if}
          <Select
            label={t('audit.what')}
            name="action"
            options={[
              { value: '', label: t('audit.anyAction') },
              ...choices(
                ACTION_TEXTS,
                items.map((row) => row.action),
                i18n.locale,
              ),
            ]}
            bind:value={action}
          />
          <Select
            label={t('audit.about')}
            name="kind"
            options={[
              { value: '', label: t('audit.anyKind') },
              ...choices(
                KIND_TEXTS,
                items.map((row) => row.kind),
                i18n.locale,
              ),
            ]}
            bind:value={kind}
          />
          <Input
            keepHint
            label={t('audit.key')}
            hint={t('audit.keyHint')}
            name="key"
            autocomplete="off"
            autocapitalize="none"
            spellcheck="false"
            error={errorOf('key')}
            oninput={() => {
              edited('key');
            }}
            bind:value={key}
          />
          <Select
            label={t('audit.category')}
            name="category"
            options={[
              { value: '', label: t('audit.anyCategory') },
              ...CATEGORIES.map((value) => ({ value, label: categoryText(value) })),
            ]}
            bind:value={category}
          />
          <Input
            keepHint
            label={t('audit.from')}
            hint={t('audit.timeHint')}
            name="from"
            type="datetime-local"
            error={errorOf('from')}
            oninput={() => {
              edited('from');
            }}
            bind:value={from}
          />
          <Input
            keepHint
            label={t('audit.until')}
            hint={t('audit.timeHint')}
            name="until"
            type="datetime-local"
            error={errorOf('until')}
            oninput={() => {
              edited('until');
            }}
            bind:value={until}
          />
        </Finder>
        <Table
          stack
          caption={t('audit.entries')}
          captionHidden
          empty={t('audit.none')}
          columns={[
            { key: 'action', label: t('audit.what'), rowHeader: true },
            { key: 'object', label: t('audit.about') },
            { key: 'who', label: t('audit.who') },
            { key: 'at', label: t('audit.at') },
            { key: 'category', label: t('audit.category') },
          ]}
          rows={items.map((row) => ({
            action: actionText(row.action),
            object: objectText(row),
            who: whoText(row),
            at: timeText(row.at),
            category: categoryText(row.category),
          }))}
        />
        <StatusMessage
          kind="status"
          message={searching ? t('audit.searching', { count: items.length }) : ''}
        />
        {#if next === undefined}
          <p>{t('audit.end')}</p>
        {:else}
          {#if stopped && !searching}
            <p>{t('audit.stopped')}</p>
          {/if}
          <div>
            <Button
              variant="secondary"
              onclick={() => {
                if (searching) {
                  stopped = true;
                } else if (!busy) {
                  void older(items);
                }
              }}
            >
              {t(searching ? 'audit.stop' : stopped ? 'audit.goOn' : 'audit.older')}
            </Button>
          </div>
        {/if}
      </Step>
    {/snippet}
  </DeskFrame>
</div>
