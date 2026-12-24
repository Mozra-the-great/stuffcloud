<script lang="ts">
  import { Button, Input, Mascot, StatusMessage } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t, type ProviderKey } from '../../i18n/pages/provider.ts';
  import { failureText } from '../failure.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import { loginPath } from '../paths.ts';
  import { sharedSession, type SessionStore } from '../session.ts';
  import {
    chooseName,
    finishSignIn,
    type FinishResult,
    type NameNeeded,
    type NameResult,
  } from './provider.ts';
  import { takeNext, takeReturned } from './trip.ts';

  /** The page the provider sends the browser back to (#36, ADR 0043): it finishes the sign-in. */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Phase =
    | { readonly kind: 'working' }
    /** `again`: the same answer can be sent once more. */
    | { readonly kind: 'stopped'; readonly again: boolean }
    | NameNeeded;

  // Before anything else of the page runs, so that the address has it for as short as possible.
  const returned = takeReturned();
  const next = takeNext();

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-name`;
  let phase = $state.raw<Phase>({ kind: 'working' });
  /** The same answer is on its way once more: its button stays. */
  let retrying = $state(false);
  let login = $state('');
  let error = $state<
    'register.loginMissing' | 'register.loginInvalid' | 'register.loginTaken' | undefined
  >();
  // A function, so that the text follows the language of the page.
  let notice = $state.raw<(() => string) | undefined>();
  let title: HTMLElement | undefined = $state();
  let heading: HTMLElement | undefined = $state();
  let open = true;
  /** Asked again after every answer: the visitor may have left meanwhile. */
  const closed = (): boolean => !open;

  const message = $derived(notice?.() ?? '');

  function leave(): void {
    navigate(next, { replace: true });
  }

  function stop(text: () => string, again = false): void {
    notice = text;
    phase = { kind: 'stopped', again };
  }

  /** Whether there is a session after all, although no answer came: then the visitor goes on. */
  async function isIn(): Promise<boolean> {
    const view = await session.read();
    if (closed()) {
      return true;
    }
    if (view?.kind === 'signed-in') {
      leave();
      return true;
    }
    return false;
  }

  type Rest = Exclude<
    FinishResult | NameResult,
    { kind: 'signed-in' | 'name-needed' | 'name-refused' | 'wait' | 'unreachable' }
  >;

  const ENDS: Readonly<Record<Rest['kind'], ProviderKey>> = {
    invalid: 'provider.invalid',
    over: 'provider.nameOver',
    'provider-off': 'provider.off',
    'provider-silent': 'provider.silent',
    // No code is asked for here, so these two are answers of something else.
    locked: 'provider.refused',
    'app-unavailable': 'provider.refused',
    refused: 'provider.refused',
  };

  async function finish(): Promise<void> {
    if (returned.kind === 'nothing') {
      // Somebody who is signed in already goes on.
      if (!(await isIn())) {
        stop(() => t('provider.nothing'));
      }
      return;
    }
    if (returned.kind === 'provider-says-no') {
      const { denied } = returned;
      stop(() => t(denied ? 'provider.denied' : 'provider.saysNo'));
      return;
    }
    const result = await finishSignIn(session, returned.answer);
    if (closed()) {
      return;
    }
    switch (result.kind) {
      case 'signed-in':
        leave();
        return;
      case 'name-needed':
        phase = result;
        await tick();
        heading?.focus();
        return;
      case 'wait':
        // The server has not looked at the answer yet.
        stop(() => failureText(result), true);
        return;
      case 'unreachable':
        if (!(await isIn())) {
          stop(() => t('provider.lost'), true);
        }
        return;
      case 'invalid':
      case 'provider-off':
      case 'provider-silent':
      case 'locked':
      case 'app-unavailable':
      case 'refused': {
        const { kind } = result;
        stop(() => t(ENDS[kind]));
      }
    }
  }

  async function again(): Promise<void> {
    notice = undefined;
    retrying = true;
    // The answer that was lost may have started a session.
    if (!(await isIn())) {
      await finish();
    }
    retrying = false;
    await tick();
    if (document.activeElement === document.body) {
      title?.focus();
    }
  }

  onMount(() => {
    void finish();
    return (): void => {
      open = false;
    };
  });

  function checkName(): string | undefined {
    error = login.trim() === '' ? 'register.loginMissing' : undefined;
    return error === undefined ? undefined : 'username';
  }

  async function send(ticket: string): Promise<string | undefined> {
    notice = undefined;
    const result = await chooseName(session, ticket, login.trim());
    if (closed()) {
      return undefined;
    }
    switch (result.kind) {
      case 'signed-in':
        leave();
        return undefined;
      case 'name-refused':
        error = result.taken ? 'register.loginTaken' : 'register.loginInvalid';
        return 'username';
      case 'wait':
        notice = () => failureText(result);
        return undefined;
      case 'unreachable':
        if (!(await isIn())) {
          notice = () => t('provider.nameLost');
        }
        return undefined;
      case 'over':
      case 'provider-off':
      case 'provider-silent':
      case 'locked':
      case 'app-unavailable':
      case 'refused': {
        const { kind } = result;
        stop(() => t(ENDS[kind]));
        await tick();
        title?.focus();
        return undefined;
      }
    }
  }

  function limit(until: Date | undefined): string {
    return until === undefined
      ? t('provider.nameTries')
      : t('provider.nameUntil', { time: i18n.date(until, { timeStyle: 'short' }) });
  }
</script>

<section class="page" aria-busy={phase.kind === 'working' || retrying}>
  <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
  <h1 class="page-title" tabindex="-1" bind:this={title}>{t('provider.title')}</h1>
  {#if phase.kind === 'working'}
    <p>{t('provider.working')}</p>
  {:else if phase.kind === 'name-needed'}
    {@const { ticket, taken, until } = phase}
    <h2 id={headingId} tabindex="-1" bind:this={heading}>{t('provider.nameTitle')}</h2>
    <p>
      {taken === undefined
        ? t('provider.nameImpossible')
        : t('provider.nameTaken', { name: taken })}
    </p>
    <p>{limit(until)}</p>
    <AccountForm
      labelledby={headingId}
      submit={t('register.submit')}
      working={t('register.working')}
      check={checkName}
      send={() => send(ticket)}
    >
      <Input
        label={t('register.login')}
        hint={t('register.loginHint')}
        keepHint
        name="username"
        autocomplete="username"
        autocapitalize="none"
        spellcheck={false}
        error={error === undefined ? '' : t(error)}
        oninput={() => {
          error = undefined;
        }}
        bind:value={login}
      />
    </AccountForm>
  {/if}
  <!-- One region for all steps, there before it has anything to say. -->
  <StatusMessage kind="alert" {message} />
  {#if phase.kind === 'stopped' && phase.again}
    <Button loading={retrying} loadingLabel={t('provider.working')} onclick={() => void again()}>
      {t('provider.again')}
    </Button>
  {/if}
  {#if phase.kind !== 'working'}
    <p><a href={loginPath(next)}>{t('provider.toLogin')}</a></p>
  {/if}
</section>

<style>
  h2,
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p {
    max-width: var(--k-prose-measure);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
