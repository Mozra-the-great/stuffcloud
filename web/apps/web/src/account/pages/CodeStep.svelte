<script lang="ts">
  import { Button, Input } from '@mozra-the-great/kern';
  import { tick, untrack } from 'svelte';
  import { t } from '../../i18n/pages/account.ts';
  import type { CodeMethod } from '../answers.ts';
  import { readCode } from '../code.ts';
  import { keepingFocus } from '../focus.ts';

  interface Props {
    /** What the button says while the code is on its way. */
    working?: string;
    /** What the server offers; the first one is asked for. Never empty. */
    methods: readonly CodeMethod[];
    /** Which kind of code is asked for, for the messages of the page. */
    method?: CodeMethod | undefined;
    /** Resolves to `true` when the code was wrong. */
    onsubmit: (code: string) => Promise<boolean>;
    onrestart: () => void;
    /** The visitor switched to the other kind of code. */
    onswitch: () => void;
  }

  let { working, methods, method = $bindable(), onsubmit, onrestart, onswitch }: Props = $props();

  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let form: HTMLFormElement | undefined = $state();
  let text = $state('');
  let malformed = $state(false);
  let busy = $state(false);

  const asked = $derived(method ?? methods[0] ?? 'totp');
  const other = $derived(methods.find((name) => name !== asked));

  function focusField(): void {
    form?.querySelector('input')?.focus();
  }

  // The step takes the place of the password form: the visitor goes on in its one field, and the name of
  // the form (the heading) is read with it.
  $effect(() => {
    untrack(focusField);
  });

  async function switchTo(next: CodeMethod): Promise<void> {
    method = next;
    text = '';
    malformed = false;
    onswitch();
    await tick();
    focusField();
  }

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (busy) {
      return;
    }
    const code = readCode(asked, text);
    malformed = code === undefined;
    if (code === undefined) {
      focusField();
      return;
    }
    busy = true;
    const wrong = await keepingFocus(async () => {
      const refused = await onsubmit(code);
      busy = false;
      await tick();
      return refused;
    });
    if (wrong) {
      text = '';
      focusField();
    }
  }
</script>

<form
  method="post"
  novalidate
  aria-labelledby={headingId}
  bind:this={form}
  onsubmit={(event) => void submit(event)}
>
  <h2 id={headingId}>{t('login.secondStep')}</h2>
  {#key asked}
    {#if asked === 'totp'}
      <Input
        label={t('login.totp')}
        hint={t('login.totpHint')}
        error={malformed ? t('login.totpForm') : ''}
        name="code"
        autocomplete="one-time-code"
        inputmode="numeric"
        placeholder="000-000"
        oninput={() => {
          malformed = false;
        }}
        bind:value={text}
      />
    {:else}
      <Input
        label={t('login.recovery')}
        hint={t('login.recoveryHint')}
        error={malformed ? t('login.recoveryForm') : ''}
        name="recovery-code"
        autocomplete="off"
        autocapitalize="characters"
        spellcheck={false}
        oninput={() => {
          malformed = false;
        }}
        bind:value={text}
      />
    {/if}
  {/key}
  <div class="actions">
    <Button type="submit" loading={busy} loadingLabel={working ?? t('login.working')}>
      {t('login.confirm')}
    </Button>
    {#if other !== undefined}
      <Button variant="secondary" disabled={busy} onclick={() => void switchTo(other)}>
        {other === 'totp' ? t('login.useTotp') : t('login.useRecovery')}
      </Button>
    {/if}
    <Button variant="ghost" disabled={busy} onclick={onrestart}>{t('login.restart')}</Button>
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
  }

  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
