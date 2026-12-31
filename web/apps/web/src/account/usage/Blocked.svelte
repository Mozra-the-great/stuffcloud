<script lang="ts">
  import { Button, Textarea } from '@mozra-the-great/kern';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/usage.ts';
  import type { Desk } from '../desk/desk.svelte.ts';
  import Step from '../desk/Step.svelte';
  import AccountForm from '../pages/AccountForm.svelte';
  import type { SessionStore } from '../session.ts';
  import { MAX_APPEAL, sendAppeal, type OwnSite } from './usage.ts';

  /** An own site that a moderator took down: what they say about it, and what the owner says against it (#55, ADR 0084). */
  interface Props {
    session: SessionStore;
    desk: Desk<OwnSite>;
    site: OwnSite;
    /** Back to the list, which is read again when something may have changed. */
    onback: (changed: boolean) => Promise<void>;
  }

  let { session, desk, site, onback }: Props = $props();

  const uid = $props.id();
  let text = $state('');
  let error = $state.raw<(() => string) | undefined>();

  const wrong = (): string => t('usage.appealWrong', { max: MAX_APPEAL });

  function check(): string | undefined {
    desk.clear();
    const { length } = Array.from(text.trim());
    error = length === 0 ? () => t('usage.appealMissing') : length > MAX_APPEAL ? wrong : undefined;
    return error === undefined ? undefined : 'text';
  }

  async function send(): Promise<string | undefined> {
    const answer = await sendAppeal(session, site, text.trim());
    if (desk.closed()) {
      return undefined;
    }
    if (answer.kind === 'fields') {
      error = wrong;
      return 'text';
    }
    const { address } = site;
    if (answer.kind === 'done') {
      await onback(true);
      desk.result = (): string => t('usage.appealSent', { address });
      return undefined;
    }
    await desk.stop(answer, {
      conflict: () => t('usage.appealNotNow'),
      unreachable: () => t('usage.appealUnsure'),
    });
    if (answer.kind === 'conflict' || answer.kind === 'gone') {
      await onback(answer.kind === 'conflict');
    }
    return undefined;
  }
</script>

<Step {desk} title={t('usage.blockedOne', { address: site.address })}>
  <p>{t('usage.blockedWhat')}</p>
  {#if site.message !== undefined}
    <h3>{t('usage.message')}</h3>
    <blockquote dir="auto">{site.message}</blockquote>
  {/if}
  {#if site.appealedAt !== undefined}
    <p>
      {t('usage.appealed', {
        date: i18n.date(site.appealedAt, { dateStyle: 'medium', timeStyle: 'short' }),
      })}
    </p>
  {:else}
    <h3 id="{uid}-appeal">{t('usage.appeal')}</h3>
    <p>{t('usage.appealWhat')}</p>
    <AccountForm
      labelledby="{uid}-appeal"
      submit={t('usage.appealSend')}
      working={t('factor.working')}
      {check}
      {send}
    >
      <Textarea
        keepHint
        label={t('usage.appealText')}
        hint={t('usage.appealHint', { max: MAX_APPEAL })}
        name="text"
        rows={5}
        error={error?.() ?? ''}
        oninput={() => {
          error = undefined;
        }}
        bind:value={text}
      />
    </AccountForm>
  {/if}
  <div>
    <Button
      variant="secondary"
      onclick={() => {
        desk.clear();
        void onback(false);
      }}
    >
      {t('usage.toList')}
    </Button>
  </div>
</Step>

<style>
  h3,
  blockquote {
    margin: 0;
  }

  h3 {
    font-size: var(--k-text-lg);
    font-weight: 500;
  }

  blockquote {
    max-width: var(--k-prose-measure);
    padding-inline-start: var(--k-space-4);
    border-inline-start: var(--k-border-w) solid var(--k-border);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
