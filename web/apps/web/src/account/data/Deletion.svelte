<script lang="ts" generics="Item">
  import { Button, Input } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/data.ts';
  import type { Desk } from '../desk/desk.svelte.ts';
  import Step from '../desk/Step.svelte';
  import AccountForm from '../pages/AccountForm.svelte';
  import TokenTable from '../tokens/TokenTable.svelte';
  import { goesLines, staysLines, type Goes } from './data.ts';

  /**
   * The question before an account is deleted, of the own one and in the admin area: what goes, what stays, and
   * the login name to type, so that no single press does it.
   */
  interface Props {
    desk: Desk<Item>;
    goes: Goes;
    /** What cannot be undone, and what else there is. */
    warning: string;
    /** Who hears of it by mail. */
    mail: string | undefined;
    onconfirm: () => Promise<void>;
    oncancel: () => void;
  }

  let { desk, goes, warning, mail, onconfirm, oncancel }: Props = $props();

  const uid = $props.id();
  let typed = $state('');
  let wrong = $state(false);
</script>

<Step {desk} title={t('data.delete.ask', { login: goes.login })}>
  <p id="{uid}-warning">{warning}</p>
  <h3>{t('data.delete.goes')}</h3>
  <ul>
    {#each goesLines(goes) as line (line)}
      <li>{line}</li>
    {/each}
  </ul>
  {#if goes.tokens.length > 0}
    <TokenTable caption={t('data.goes.tokenTable')} tokens={goes.tokens} login={goes.login} />
  {/if}
  <h3>{t('data.delete.stays')}</h3>
  <ul>
    {#each staysLines(goes) as line (line)}
      <li>{line}</li>
    {/each}
  </ul>
  <p>{t('data.delete.nameFree', { login: goes.login })}</p>
  {#if mail !== undefined}
    <p>{mail}</p>
  {/if}
  <AccountForm
    labelledby="{uid}-warning"
    submit={t('data.delete.now')}
    working={t('factor.working')}
    danger
    check={() => {
      wrong = typed.trim() !== goes.login;
      return wrong ? 'confirm-login' : undefined;
    }}
    send={async () => {
      desk.clear();
      desk.working = true;
      await onconfirm();
      desk.working = false;
      return undefined;
    }}
  >
    <Input
      label={t('data.delete.type', { login: goes.login })}
      name="confirm-login"
      autocomplete="off"
      autocapitalize="none"
      spellcheck="false"
      error={wrong ? t('data.delete.wrong', { login: goes.login }) : ''}
      oninput={() => {
        wrong = false;
      }}
      bind:value={typed}
    />
  </AccountForm>
  <div>
    <Button variant="secondary" disabled={desk.working} onclick={oncancel}>
      {t('factor.cancel')}
    </Button>
  </div>
</Step>

<style>
  h3 {
    margin: 0;
    font-size: var(--k-text-lg);
    font-weight: 500;
  }

  ul {
    display: grid;
    gap: var(--k-space-2);
    margin: 0;
    padding-left: var(--k-space-6);
    max-width: var(--k-prose-measure);
  }
</style>
