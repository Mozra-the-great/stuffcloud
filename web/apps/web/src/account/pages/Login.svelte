<script lang="ts">
  import { Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import type { RouteProps } from '../../app/router/router.svelte.ts';
  import { t } from '../../i18n/pages/account.ts';
  import type { Challenge, CodeMethod } from '../answers.ts';
  import { returnPath } from '../paths.ts';
  import { sharedSession, type Refusal, type SessionStore, type SignInResult } from '../session.ts';
  import { waitOf } from '../wait.ts';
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
  let method = $state<CodeMethod | undefined>();
  let refusal = $state.raw<Refusal | undefined>();
  let open = true;
  let submitted = false;

  const message = $derived(refusal === undefined ? '' : textOf(refusal));

  function textOf(reason: Refusal): string {
    switch (reason.kind) {
      case 'invalid':
        return challenge === undefined ? t('login.invalid') : t('login.invalidCode');
      case 'wait': {
        const text = waitText(reason.seconds);
        return challenge !== undefined &&
          method === 'totp' &&
          challenge.methods.includes('recovery_code')
          ? `${text} ${t('login.orRecovery')}`
          : text;
      }
      case 'locked':
        return t('login.locked');
      case 'unreachable':
        return t('login.unreachable');
      case 'refused':
        return t('login.refused');
    }
  }

  function waitText(seconds: number | undefined): string {
    if (seconds === undefined) {
      return t('login.wait');
    }
    const { unit, count } = waitOf(seconds);
    switch (unit) {
      case 'seconds':
        return t('login.wait.seconds', { count });
      case 'minutes':
        return t('login.wait.minutes', { count });
      case 'hours':
        return t('login.wait.hours', { count });
    }
  }

  function leave(): void {
    navigate(returnPath(query), { replace: true });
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
      } else if (view.kind === 'signed-in') {
        leave();
      }
    });
    return (): void => {
      open = false;
    };
  });

  /** Sends one step and shows its outcome; `true` when what was typed is wrong. */
  async function send(step: () => Promise<SignInResult>): Promise<boolean> {
    submitted = true;
    refusal = undefined;
    const result = await step();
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
        challenge = result.challenge;
        method = result.challenge.methods[0];
        return false;
      case 'invalid':
      case 'wait':
      case 'locked':
      case 'unreachable':
      case 'refused':
        refusal = result;
        return result.kind === 'invalid';
    }
  }

  async function restart(): Promise<void> {
    challenge = undefined;
    refusal = undefined;
    await tick();
    steps?.querySelector('input')?.focus();
  }
</script>

<section class="page">
  <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
  <h1 class="page-title" id={headingId}>{t('login.title')}</h1>
  <div class="steps" bind:this={steps}>
    {#if challenge === undefined}
      <PasswordStep
        labelledby={headingId}
        onsubmit={(login: string, password: string) => send(() => session.signIn(login, password))}
      />
    {:else}
      {@const current = challenge}
      <CodeStep
        methods={current.methods}
        bind:method
        onsubmit={(code: string) => send(() => session.confirm(current, code))}
        onrestart={() => void restart()}
        onswitch={() => {
          refusal = undefined;
        }}
      />
    {/if}
    <!-- One region for both steps, there before it has anything to say. -->
    <StatusMessage kind="alert" {message} />
  </div>
</section>

<style>
  .steps {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    width: 100%;
    max-width: 420px;
  }
</style>
