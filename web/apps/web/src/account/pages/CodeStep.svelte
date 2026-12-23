<script lang="ts">
  import { Button, Input } from '@mozra-the-great/kern';
  import { tick, untrack } from 'svelte';
  import { t, type AccountKey } from '../../i18n/pages/account.ts';
  import type { StepMethod } from '../answers.ts';
  import { readCode } from '../code.ts';
  import { keepingFocus } from '../focus.ts';

  interface Props {
    /** What the button says while the code is on its way. */
    working?: string;
    /** What the server offers; the first one is asked for. Never empty. */
    methods: readonly StepMethod[];
    /** What is asked for, for the messages of the page. */
    method?: StepMethod | undefined;
    /** Resolves to `true` when the code was wrong. */
    onsubmit: (code: string) => Promise<boolean>;
    /** Asks for a passkey; needed when `methods` has it. */
    onpasskey?: (() => Promise<void>) | undefined;
    onrestart: () => void;
    /** The visitor switched to another way; a passkey that is asked for is not needed any more. */
    onswitch: () => void;
  }

  let {
    working,
    methods,
    method = $bindable(),
    onsubmit,
    onpasskey,
    onrestart,
    onswitch,
  }: Props = $props();

  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let form: HTMLFormElement | undefined = $state();
  let text = $state('');
  let malformed = $state(false);
  let busy = $state(false);
  /** The passkey prompt that is waited for; another way or another prompt takes its place. */
  let prompt = 0;

  const OTHERS: Readonly<Record<StepMethod, AccountKey>> = {
    totp: 'login.useTotp',
    passkey: 'login.usePasskey',
    recovery_code: 'login.useRecovery',
  };

  const asked = $derived(method ?? methods[0] ?? 'totp');
  const others = $derived(methods.filter((name) => name !== asked));
  // A prompt of the browser can stay open for minutes: the other ways stay open next to it.
  const blocked = $derived(busy && asked !== 'passkey');

  function focusField(): void {
    form?.querySelector<HTMLElement>('input, button[type="submit"]')?.focus();
  }

  // The step takes the place of the password form: the visitor goes on in its one field, and the name of
  // the form (the heading) is read with it.
  $effect(() => {
    untrack(focusField);
  });

  async function switchTo(next: StepMethod): Promise<void> {
    prompt += 1;
    busy = false;
    method = next;
    text = '';
    malformed = false;
    onswitch();
    await tick();
    focusField();
  }

  async function askPasskey(): Promise<void> {
    prompt += 1;
    const mine = prompt;
    busy = true;
    await keepingFocus(async () => {
      await onpasskey?.();
      if (mine === prompt) {
        busy = false;
      }
      await tick();
    });
  }

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (busy) {
      return;
    }
    if (asked === 'passkey') {
      await askPasskey();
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
    {:else if asked === 'passkey'}
      <p>{t('login.passkeyHint')}</p>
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
    <Button
      type="submit"
      loading={busy}
      loadingLabel={asked === 'passkey' ? t('passkey.waiting') : (working ?? t('login.working'))}
    >
      {t(asked === 'passkey' ? OTHERS.passkey : 'login.confirm')}
    </Button>
    {#each others as other (other)}
      <Button variant="secondary" disabled={blocked} onclick={() => void switchTo(other)}>
        {t(OTHERS[other])}
      </Button>
    {/each}
    <Button variant="ghost" disabled={blocked} onclick={onrestart}>{t('login.restart')}</Button>
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
  }

  h2,
  p {
    margin: 0;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
