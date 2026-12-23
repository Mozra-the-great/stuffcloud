<script lang="ts">
  import { Button, StatusMessage, Table } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import type { WrongFields } from '../../account/outcomes.ts';
  import { failureText } from '../../account/failure.ts';
  import { keepingFocus } from '../../account/focus.ts';
  import type { Failure } from '../../account/session.ts';
  import type { SignedOut } from '../../account/outcomes.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import type { AdminPageProps } from '../pages.ts';
  import {
    outdated,
    placeText,
    readSecrets,
    reasonText,
    rewrapSecrets,
    type SecretsStatus,
  } from '../secrets.ts';
  import type { Forbidden } from '../settings.ts';

  /** What the server says about the secrets it stores, and the step after a new key: encrypting them again. */
  let { session, onsignedout, onforbidden }: AdminPageProps = $props();

  let status = $state.raw<SecretsStatus | undefined>();
  let silent = $state(false);
  /** How many secrets the server would encrypt again, while the visitor decides. */
  let asking = $state<number | undefined>();
  let working = $state(false);
  let notice = $state.raw<(() => string) | undefined>();
  let result = $state.raw<(() => string) | undefined>();
  let heading: HTMLElement | undefined = $state();
  let open = true;
  const closed = (): boolean => !open;
  const old = $derived(status === undefined ? 0 : outdated(status));

  function refuse(answer: SignedOut | Forbidden | WrongFields | Failure): void {
    switch (answer.kind) {
      case 'signed-out':
        onsignedout();
        break;
      case 'forbidden':
        onforbidden();
        break;
      case 'fields':
        notice = () => failureText({ kind: 'refused' });
        break;
      case 'wait':
      case 'locked':
      case 'unreachable':
      case 'refused':
        notice = () => failureText(answer);
        break;
    }
  }

  async function load(): Promise<void> {
    silent = false;
    const found = await readSecrets(session);
    if (closed()) {
      return;
    }
    if (found.kind === 'read') {
      status = found.status;
    } else {
      silent = true;
      refuse(found);
    }
  }

  onMount(() => {
    void load();
    return (): void => {
      open = false;
    };
  });

  async function show(count: number | undefined): Promise<void> {
    asking = count;
    await tick();
    heading?.focus();
  }

  async function rewrap(dryRun: boolean): Promise<void> {
    notice = undefined;
    result = undefined;
    const answer = await rewrapSecrets(session, dryRun);
    if (closed()) {
      return;
    }
    if (answer.kind === 'no-key') {
      await load();
      notice = () => t('admin.secrets.gone');
      await show(undefined);
    } else if (answer.kind !== 'done') {
      refuse(answer);
    } else if (dryRun) {
      await show(answer.rewrapped);
    } else {
      const { rewrapped, failed } = answer;
      await load();
      result = () => t('admin.secrets.rewrapped', { count: rewrapped });
      notice = failed === 0 ? undefined : () => t('admin.secrets.failed', { count: failed });
      await show(undefined);
    }
  }

  async function run(work: () => Promise<void>): Promise<void> {
    working = true;
    await keepingFocus(async () => {
      await work();
      working = false;
      await tick();
    });
  }
</script>

<div class="secrets">
  {#if status === undefined}
    {#if silent}
      <div>
        <Button
          variant="secondary"
          onclick={() => {
            notice = undefined;
            void load();
          }}
        >
          {t('admin.retry')}
        </Button>
      </div>
    {:else}
      <p>{t('admin.secrets.loading')}</p>
    {/if}
  {:else if asking !== undefined}
    <h2 tabindex="-1" bind:this={heading}>{t('admin.secrets.ask', { count: asking })}</h2>
    <p>{t('admin.secrets.askWhat')}</p>
    <div class="actions">
      <Button
        loading={working}
        loadingLabel={t('factor.working')}
        onclick={() => void run(() => rewrap(false))}
      >
        {t('admin.secrets.rewrap')}
      </Button>
      <Button
        variant="secondary"
        disabled={working}
        onclick={() => {
          notice = undefined;
          void show(undefined);
        }}
      >
        {t('factor.cancel')}
      </Button>
    </div>
  {:else}
    <h2 tabindex="-1" bind:this={heading}>
      {t(status.writable ? 'admin.secrets.on' : 'admin.secrets.off')}
    </h2>
    <p>{status.writable ? t('admin.secrets.onWhat') : reasonText(status.reason)}</p>
    {#if status.keys.length > 0}
      <Table
        stack
        caption={t('admin.secrets.keys')}
        columns={[
          { key: 'id', label: t('admin.secrets.key'), rowHeader: true },
          { key: 'use', label: t('admin.secrets.use') },
          { key: 'count', label: t('admin.secrets.count') },
        ]}
        rows={status.keys.map(({ id, configured, secrets }) => ({
          id,
          use: t(
            !configured
              ? 'admin.secrets.missing'
              : id === status?.active_key
                ? 'admin.secrets.active'
                : 'admin.secrets.old',
          ),
          count: secrets,
        }))}
      />
    {/if}
    {#if status.unavailable.length > 0}
      <h2>{t('admin.secrets.unavailable')}</h2>
      <ul>
        {#each status.unavailable as secret (placeText(secret))}
          <li>{placeText(secret)}: {reasonText(secret.reason)}</li>
        {/each}
      </ul>
    {/if}
    {#if status.writable && old > 0}
      <p>{t('admin.secrets.outdated', { count: old })}</p>
      <div>
        <Button
          loading={working}
          loadingLabel={t('factor.working')}
          onclick={() => void run(() => rewrap(true))}
        >
          {t('admin.secrets.rewrap')}
        </Button>
      </div>
    {/if}
  {/if}
  <StatusMessage kind="status" tone="ok" message={result?.() ?? ''} />
  <StatusMessage kind="alert" message={notice?.() ?? ''} />
</div>

<style>
  .secrets {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
  }

  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p,
  ul {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
