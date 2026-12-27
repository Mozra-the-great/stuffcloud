<script lang="ts">
  import { Button, Input, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import { getNavigate } from '../../app/context.ts';
  import { t } from '../../i18n/pages/second-factor.ts';
  import type { StepMethod } from '../answers.ts';
  import { failureText } from '../failure.ts';
  import { keepingFocus } from '../focus.ts';
  import { passkeyText } from '../passkey-text.ts';
  import {
    readWays,
    stepUpWithPasskey,
    UNKNOWN_WAYS,
    type PasskeyStepUpResult,
  } from '../passkey.ts';
  import PasskeyOffer from '../PasskeyOffer.svelte';
  import AccountForm from '../pages/AccountForm.svelte';
  import CodeStep from '../pages/CodeStep.svelte';
  import { confirmingProvider } from '../provider/links.ts';
  import { beginStepUp, type BeginStepUpResult } from '../provider/provider.ts';
  import ProviderOffer from '../provider/ProviderOffer.svelte';
  import { keepTrip } from '../provider/trip.ts';
  import type { SessionStore } from '../session.ts';
  import { stepUp, type StepUpResult } from '../step-up.ts';

  /**
   * Asks for the password again, and for a code when the account has a second factor, before a change the
   * server takes only from a session that has just confirmed them. A passkey does it alone,
   * and so does a new login at the provider, which leaves the page: the visitor then starts the change again.
   */
  interface Props {
    session: SessionStore;
    /** Whose password it is, for password managers. */
    login: string;
    /** What went wrong, for the alert region of the page; `undefined` empties it. */
    notify: (message: (() => string) | undefined) => void;
    /** The session is fresh: goes on with what needed it. */
    onconfirmed: () => Promise<void>;
    onsignedout: () => Promise<void>;
    oncancel: () => void;
  }

  let { session, login, notify, onconfirmed, onsignedout, oncancel }: Props = $props();

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let box: HTMLElement | undefined = $state();
  let password = $state('');
  let error = $state<'password.currentMissing' | 'password.currentWrong' | undefined>();
  let step = $state<'password' | 'code'>('password');
  let method = $state<StepMethod | undefined>();
  let ways = $state.raw(UNKNOWN_WAYS);
  /** The passkey prompt that is waited for: whatever else the visitor does closes it. */
  let prompt = $state.raw<AbortController | undefined>();
  /** What the provider that can confirm the session is called. */
  let provider = $state<string | undefined>();
  /** The address at the provider is waited for; whatever else the visitor does keeps them here. */
  let leaving = $state(false);
  let open = true;

  // The passkey is offered next to the password already.
  const methods = $derived(ways.methods.filter((name) => name !== 'passkey'));

  function focusPassword(): void {
    box?.querySelector<HTMLInputElement>('input[name="current-password"]')?.focus();
  }

  // The step takes the place of a button the visitor has pressed: they go on in its field.
  onMount(() => {
    focusPassword();
    void readWays(session).then((found) => {
      ways = found;
    });
    void confirmingProvider(session).then((name) => {
      provider = name;
    });
    return (): void => {
      open = false;
      closePrompt();
    };
  });

  function closePrompt(): void {
    prompt?.abort();
    prompt = undefined;
  }

  async function backToPassword(): Promise<void> {
    step = 'password';
    await tick();
    focusPassword();
  }

  /** Sends what was typed; `true` when the code was wrong. */
  async function confirm(code?: string): Promise<boolean> {
    closePrompt();
    leaving = false;
    notify(undefined);
    return show(await stepUp(session, password, code));
  }

  async function askPasskey(): Promise<void> {
    const mine = new AbortController();
    prompt = mine;
    leaving = false;
    notify(undefined);
    error = undefined;
    let replaced = false;
    await keepingFocus(
      async () => {
        const result = await stepUpWithPasskey(session, mine.signal);
        // Something else has taken its place, and that one goes on: the change must not be made twice.
        replaced = prompt !== mine;
        if (replaced) {
          return;
        }
        prompt = undefined;
        await show(result);
        await tick();
      },
      () => !replaced,
    );
  }

  async function askProvider(): Promise<void> {
    closePrompt();
    notify(undefined);
    error = undefined;
    leaving = true;
    await keepingFocus(async () => {
      const result = await beginStepUp(session);
      if (!open || !leaving) {
        return;
      }
      if (result.kind === 'leave') {
        const { pathname, search } = window.location;
        if (keepTrip({ purpose: 'step-up', next: pathname + search })) {
          navigate(result.address);
          return;
        }
        leaving = false;
        notify(() => t('factor.noStorage'));
      } else {
        leaving = false;
        await show(result);
      }
      await tick();
    });
  }

  async function show(
    result: StepUpResult | PasskeyStepUpResult | Exclude<BeginStepUpResult, { kind: 'leave' }>,
  ): Promise<boolean> {
    if (result.kind === 'confirmed' && result.recoveryCodesLeft !== undefined) {
      toast.warn(t('login.codesLeft', { count: result.recoveryCodesLeft }), { duration: 0 });
    }
    if (!open) {
      return false;
    }
    switch (result.kind) {
      case 'confirmed':
        await onconfirmed();
        return false;
      case 'signed-out':
        await onsignedout();
        return false;
      case 'password-wrong':
        error = 'password.currentWrong';
        password = '';
        await backToPassword();
        return false;
      case 'code-needed':
        step = 'code';
        method = methods[0];
        return false;
      case 'code-wrong':
        notify(() => t('password.codeWrong'));
        return true;
      case 'fields':
        notify(() => failureText({ kind: 'refused' }));
        return false;
      case 'wait':
        notify(() =>
          step === 'code' && method === 'totp'
            ? `${failureText(result)} ${t('login.orRecovery')}`
            : failureText(result),
        );
        return false;
      case 'prompt':
      case 'passkey-refused':
      case 'no-passkey':
      case 'passkeys-off':
        notify(() => passkeyText(result, 'confirm'));
        return false;
      case 'provider-silent':
        notify(() => t('factor.providerSilent'));
        return false;
      case 'provider-off':
      case 'not-linked':
        provider = undefined;
        notify(() => t('factor.providerOff'));
        return false;
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
        notify(() => failureText(result));
        return false;
    }
  }
</script>

<!-- Back from the provider without an answer, out of the back/forward cache. -->
<svelte:window
  onpageshow={() => {
    leaving = false;
  }}
/>

<div bind:this={box}>
  {#if step === 'password'}
    <h2 id={headingId}>{t('factor.confirmTitle')}</h2>
    <p>{t('factor.confirmWhy')}</p>
    <AccountForm
      labelledby={headingId}
      submit={t('login.confirm')}
      working={t('factor.working')}
      check={() => {
        error = password === '' ? 'password.currentMissing' : undefined;
        return error === undefined ? undefined : 'current-password';
      }}
      send={async () => {
        await confirm();
        return error === undefined ? undefined : 'current-password';
      }}
    >
      <!-- For password managers only: whose password this is. -->
      <input type="text" name="username" autocomplete="username" value={login} readonly hidden />
      <Input
        label={t('password.current')}
        type="password"
        name="current-password"
        autocomplete="current-password"
        error={error === undefined ? '' : t(error)}
        oninput={() => {
          error = undefined;
        }}
        bind:value={password}
      />
    </AccountForm>
    {#if ways.passkey !== 'none'}
      <PasskeyOffer
        obstacle={ways.passkey === 'usable' ? undefined : ways.passkey}
        place="confirm"
        or={t('factor.confirmOr')}
        label={t('login.usePasskey')}
        waiting={prompt !== undefined}
        onclick={() => void askPasskey()}
      />
    {/if}
    {#if provider !== undefined}
      <ProviderOffer
        or={t('factor.confirmProvider')}
        label={provider}
        waiting={leaving}
        waitingLabel={t('login.toProvider')}
        onclick={() => void askProvider()}
      />
    {/if}
  {:else}
    <CodeStep
      working={t('factor.working')}
      {methods}
      bind:method
      onsubmit={confirm}
      onrestart={() => {
        notify(undefined);
        void backToPassword();
      }}
      onswitch={() => {
        notify(undefined);
      }}
    />
  {/if}
  <div>
    <Button variant="ghost" onclick={oncancel}>{t('factor.cancel')}</Button>
  </div>
</div>

<style>
  div {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--k-space-5);
    width: 100%;
    max-width: var(--k-width-form);
  }

  h2,
  p {
    margin: 0;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }
</style>
