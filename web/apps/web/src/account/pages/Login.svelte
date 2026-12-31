<script lang="ts">
  import { Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import type { RouteProps } from '../../app/router/router.svelte.ts';
  import { t } from '../../i18n/pages/account.ts';
  import type { Challenge, StepMethod } from '../answers.ts';
  import type { PasskeyTrouble } from '../ceremony.ts';
  import { failureText } from '../failure.ts';
  import { keepingFocus } from '../focus.ts';
  import { hostsAnonymously, readFeatures, signupMode } from '../offers.ts';
  import { passkeyText } from '../passkey-text.ts';
  import { signInWithPasskey, type PasskeySignInResult } from '../passkey.ts';
  import PasskeyOffer from '../PasskeyOffer.svelte';
  import { beginSignIn, type ProviderTrouble } from '../provider/provider.ts';
  import ProviderOffer from '../provider/ProviderOffer.svelte';
  import { keepTrip } from '../provider/trip.ts';
  import { pathAfterSignIn } from '../factor-needed/path.ts';
  import { ANONYMOUS_PATH, REGISTER_PATH, RESET_PATH, returnPath } from '../paths.ts';
  import {
    loginOf,
    sharedSession,
    type Refusal,
    type SessionStore,
    type SignInResult,
  } from '../session.ts';
  import { passkeyObstacle } from '../webauthn.ts';
  import CodeStep from './CodeStep.svelte';
  import PasswordStep from './PasswordStep.svelte';

  interface Props extends RouteProps {
    session?: SessionStore;
  }

  let { query, session = sharedSession() }: Props = $props();

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let steps: HTMLElement | undefined = $state();
  // In memory only, and gone with the page.
  let challenge = $state.raw<Challenge | undefined>();
  let method = $state<StepMethod | undefined>();
  let refusal = $state.raw<
    Refusal | PasskeyTrouble | ProviderTrouble | { readonly kind: 'sign-in-over' }
  >();
  /** Whether the instance has passkeys; without an answer it is not offered, and the password works. */
  let passkeys = $state(false);
  /** The passkey prompt that is waited for: whatever else the visitor does closes it. */
  let prompt = $state.raw<AbortController | undefined>();
  let signup = $state(false);
  /** Whether this visitor can host without an account (#54). */
  let anonymous = $state(false);
  /** What the way through a provider is called; without an answer it is not offered. */
  let provider = $state<string | undefined>();
  /** The address at the provider is waited for; whatever else the visitor does keeps them here. */
  let leaving = $state(false);
  /** The account has a passkey, and this browser cannot use one. */
  let noPasskey = $state(false);
  let open = true;
  let submitted = false;

  const message = $derived(refusal === undefined ? '' : textOf(refusal));

  function textOf(reason: NonNullable<typeof refusal>): string {
    if (reason.kind === 'invalid') {
      return challenge === undefined ? t('login.invalid') : t('login.invalidCode');
    }
    if (reason.kind === 'overdue') {
      return t('login.overdue');
    }
    if (reason.kind === 'sign-in-over') {
      return t('passkey.signInOver');
    }
    if (reason.kind === 'provider-off') {
      return t('login.providerOff');
    }
    if (reason.kind === 'provider-silent') {
      return t('login.providerSilent');
    }
    if (
      reason.kind === 'prompt' ||
      reason.kind === 'passkey-refused' ||
      reason.kind === 'no-passkey' ||
      reason.kind === 'passkeys-off'
    ) {
      return passkeyText(reason, challenge === undefined ? 'login' : 'second-step');
    }
    const text = failureText(reason);
    return reason.kind === 'wait' &&
      method === 'totp' &&
      challenge?.methods.includes('recovery_code') === true
      ? `${text} ${t('login.orRecovery')}`
      : text;
  }

  function leave(): void {
    navigate(pathAfterSignIn(session.view, returnPath(query)), { replace: true });
  }

  // The session is read when the page opens: the login needs its CSRF token, and somebody who is signed in
  // already has nothing to do here.
  onMount(() => {
    void session.read().then((view) => {
      if (!open || submitted) {
        return;
      }
      if (view === undefined) {
        refusal = { kind: 'unreachable' };
      } else if (loginOf(view) !== undefined) {
        leave();
      }
    });
    // Only an instance that is open to everybody has the link: an invitation is a link of its own.
    void signupMode(session).then((mode) => {
      signup = mode === 'open';
    });
    void hostsAnonymously(session).then((can) => {
      anonymous = can;
    });
    void readFeatures(session).then((features) => {
      passkeys = features?.passkeys === true;
      provider = features?.provider;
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

  /** The second step this browser can do: without WebAuthn the other ways come first. */
  function ownMethods(offered: Challenge): Challenge {
    const others = offered.methods.filter((name) => name !== 'passkey');
    return passkeyObstacle() === undefined || others.length === 0
      ? offered
      : { ...offered, methods: others };
  }

  /** Sends one step and shows its outcome; `true` when what was typed is wrong. */
  async function send(step: () => Promise<SignInResult>): Promise<boolean> {
    closePrompt();
    leaving = false;
    submitted = true;
    refusal = undefined;
    return show(await step());
  }

  async function show(result: SignInResult | PasskeySignInResult): Promise<boolean> {
    if (result.kind === 'signed-in' && result.recoveryCodesLeft !== undefined) {
      // Stays until it is dismissed: somebody without codes has to make new ones in time.
      toast.warn(t('login.codesLeft', { count: result.recoveryCodesLeft }), { duration: 0 });
    }
    // The visitor went elsewhere meanwhile: the session is there, the page stays where it is.
    if (!open) {
      return false;
    }
    switch (result.kind) {
      case 'signed-in':
        leave();
        return false;
      case 'second-step':
        challenge = ownMethods(result.challenge);
        method = challenge.methods[0];
        noPasskey = challenge.methods.length < result.challenge.methods.length;
        return false;
      case 'sign-in-over':
        await restart();
        refusal = result;
        return false;
      case 'prompt':
      case 'passkey-refused':
      case 'no-passkey':
      case 'passkeys-off':
      case 'invalid':
      case 'overdue':
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
        refusal = result;
        return result.kind === 'invalid';
    }
  }

  /** Asks for a passkey: the whole sign-in, or its second step. */
  async function askPasskey(): Promise<void> {
    closePrompt();
    leaving = false;
    const mine = new AbortController();
    prompt = mine;
    submitted = true;
    refusal = undefined;
    let replaced = false;
    await keepingFocus(
      async () => {
        const result = await signInWithPasskey(session, challenge?.challenge, mine.signal);
        replaced = prompt !== mine;
        // Something else has taken its place; a session that was started all the same is one.
        if (replaced && result.kind !== 'signed-in') {
          return;
        }
        prompt = undefined;
        await show(result);
        await tick();
      },
      () => !replaced,
    );
  }

  /** Asks for the address at the provider and goes there; `/login/oidc` is where the visitor comes back. */
  async function askProvider(): Promise<void> {
    closePrompt();
    submitted = true;
    refusal = undefined;
    leaving = true;
    await keepingFocus(async () => {
      const result = await beginSignIn(session);
      if (!open || !leaving) {
        return;
      }
      if (result.kind === 'leave') {
        keepTrip({ purpose: 'sign-in', next: returnPath(query) });
        navigate(result.address);
        return;
      }
      leaving = false;
      refusal = result;
      await tick();
    });
  }

  async function restart(): Promise<void> {
    closePrompt();
    challenge = undefined;
    refusal = undefined;
    await tick();
    steps?.querySelector('input')?.focus();
  }
</script>

<!-- Back from the provider without an answer: the page can come out of the back/forward cache as it was left. -->
<svelte:window
  onpageshow={() => {
    leaving = false;
  }}
/>

<section class="page">
  <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
  <h1 class="page-title" id={headingId}>{t('login.title')}</h1>
  <div class="steps" bind:this={steps}>
    {#if challenge === undefined}
      <PasswordStep
        labelledby={headingId}
        onsubmit={(login: string, password: string) => send(() => session.signIn(login, password))}
      />
      {#if passkeys}
        <PasskeyOffer
          obstacle={passkeyObstacle()}
          place="login"
          or={t('login.orPasskey')}
          label={t('login.passkey')}
          waiting={prompt !== undefined}
          onclick={() => void askPasskey()}
        />
      {/if}
      {#if provider !== undefined}
        <ProviderOffer
          or={t('login.orProvider')}
          label={provider}
          waiting={leaving}
          waitingLabel={t('login.toProvider')}
          onclick={() => void askProvider()}
        />
      {/if}
    {:else}
      {@const current = challenge}
      <CodeStep
        methods={current.methods}
        bind:method
        onsubmit={(code: string) => send(() => session.confirm(current, code))}
        onpasskey={askPasskey}
        onrestart={() => void restart()}
        onswitch={() => {
          closePrompt();
          refusal = undefined;
        }}
      />
      {#if noPasskey}
        <p>
          {passkeyText(
            { kind: 'prompt', problem: passkeyObstacle() ?? 'unsupported' },
            'second-step',
          )}
        </p>
      {/if}
    {/if}
    <!-- One region for both steps, there before it has anything to say. -->
    <StatusMessage kind="alert" {message} />
    {#if challenge === undefined}
      <ul>
        <li><a href={RESET_PATH}>{t('login.forgot')}</a></li>
        {#if signup}
          <li><a href={REGISTER_PATH}>{t('login.register')}</a></li>
        {/if}
        {#if anonymous}
          <li><a href={ANONYMOUS_PATH}>{t('login.anonymous')}</a></li>
        {/if}
      </ul>
    {/if}
  </div>
</section>

<style>
  .steps {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    width: 100%;
    max-width: var(--k-width-form);
  }

  p {
    margin: 0;
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }

  ul {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-2) var(--k-space-5);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
    display: inline-flex;
    align-items: center;
    min-height: var(--k-control-h);
  }
</style>
