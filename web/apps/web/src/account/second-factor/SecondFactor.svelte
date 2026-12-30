<script lang="ts">
  import { Button, Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import type { RouteProps } from '../../app/router/router.svelte.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t, type FactorKey } from '../../i18n/pages/factor-page.ts';
  import { t as neededText } from '../../i18n/pages/factor-needed.ts';
  import Locked from '../factor-needed/Locked.svelte';
  import Needed from '../factor-needed/Needed.svelte';
  import OtherWays from '../factor-needed/OtherWays.svelte';
  import { failureText } from '../failure.ts';
  import { keepingFocus } from '../focus.ts';
  import {
    ACCOUNT_PATH,
    LOGIN_PATH,
    loginPath,
    returnPath,
    SECOND_FACTOR_PATH,
    withNext,
  } from '../paths.ts';
  import { loginOf, sharedSession, type SessionStore } from '../session.ts';
  import Codes from './Codes.svelte';
  import Enrol from './Enrol.svelte';
  import {
    confirmEnrolment,
    readSecondFactor,
    renewCodes,
    startEnrolment,
    turnOff,
    type Enrolment,
    type Refused,
    type SecondFactor,
  } from './second-factor.ts';
  import StepUp from './StepUp.svelte';

  interface Props extends RouteProps {
    session?: SessionStore;
  }

  let { query, session = sharedSession() }: Props = $props();

  type Action = 'enrol' | 'codes' | 'off';

  /** What the page shows. The secret and the codes are in here and nowhere else, so leaving a step drops them. */
  type Phase =
    | { readonly kind: 'overview' }
    /** Says what the action does, and asks. */
    | { readonly kind: 'ask'; readonly action: 'codes' | 'off' }
    | { readonly kind: 'step-up'; readonly action: Action }
    | { readonly kind: 'enrol'; readonly enrolment: Enrolment }
    | { readonly kind: 'codes'; readonly codes: readonly string[] };

  /** From so few codes on the page says that new ones are due. */
  const FEW_CODES = 3;

  type Question = readonly [title: FactorKey, what: FactorKey, button: FactorKey];
  const ASK: Readonly<Record<'codes' | 'off' | 'app-off', Question>> = {
    codes: ['factor.askCodes', 'factor.askCodesWhat', 'factor.makeCodes'],
    off: ['factor.askOff', 'factor.askOffWhat', 'factor.turnOff'],
    'app-off': ['factor.askAppOff', 'factor.askAppOffWhat', 'factor.turnOff'],
  };

  const TITLES: Readonly<Record<SecondFactor['status'], FactorKey>> = {
    off: 'factor.isOff',
    pending: 'factor.isPending',
    active: 'factor.isOn',
  };

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-step`;
  let login = $state('');
  let factor = $state.raw<SecondFactor | undefined>();
  let phase = $state.raw<Phase>({ kind: 'overview' });
  /** The server asks a second factor of this account, and it has none: nothing else works until it does (ADR 0077). */
  let held = $state(false);
  /** The time for that is over: only signing out works (ADR 0080). */
  let locked = $state(false);
  let leaving = $state(false);
  let working = $state<Action | undefined>();
  let uncertain = $state(false);
  let unreachable = $state(false);
  // A function, so that the text follows the language of the page.
  let notice = $state.raw<(() => string) | undefined>();
  let heading: HTMLElement | undefined = $state();
  let open = true;
  /** Asked again after every answer: the visitor may have left meanwhile. */
  const closed = (): boolean => !open;

  const message = $derived(notice?.() ?? '');
  /** A passkey is a second factor too: then the app is only one of them. */
  const withPasskey = $derived(factor !== undefined && factor.passkeys > 0);

  function titleOf(status: SecondFactor['status']): FactorKey {
    return withPasskey && status === 'off' ? 'factor.appOff' : TITLES[status];
  }

  function offText(status: SecondFactor['status']): FactorKey {
    if (withPasskey) {
      return status === 'off' ? 'factor.appOffWhat' : 'factor.appPendingWhat';
    }
    return status === 'off' ? 'factor.offWhat' : 'factor.pendingWhat';
  }

  function say(key: FactorKey): void {
    notice = () => t(key);
  }

  /** Shows another step and puts the focus on its heading (the step-up takes it into its field). */
  async function show(next: Phase): Promise<void> {
    phase = next;
    uncertain = false;
    await tick();
    heading?.focus();
  }

  function toLogin(reason?: FactorKey): void {
    if (reason !== undefined) {
      toast.warn(t(reason), { duration: 0 });
    }
    // Whoever was on the way somewhere still is, after signing in again.
    const back = held ? withNext(SECOND_FACTOR_PATH, returnPath(query)) : SECOND_FACTOR_PATH;
    navigate(loginPath(back), { replace: true });
  }

  /**
   * Asks who is signed in and what the second factor is. `gone`: the page is closed, or there is no session
   * and the login page follows; `silent`: there is no usable answer.
   */
  async function refresh(signedOut?: FactorKey): Promise<'known' | 'silent' | 'gone'> {
    const view = await session.read();
    if (closed()) {
      return 'gone';
    }
    if (view === undefined) {
      return 'silent';
    }
    const signedIn = loginOf(view);
    if (signedIn === undefined) {
      toLogin(signedOut);
      return 'gone';
    }
    locked = view.kind === 'factor-overdue';
    if (locked) {
      login = signedIn;
      phase = { kind: 'overview' };
      return 'known';
    }
    const found = await readSecondFactor(session);
    if (closed()) {
      return 'gone';
    }
    if (found === undefined) {
      return 'silent';
    }
    login = signedIn;
    held = view.kind === 'factor-missing';
    factor = found;
    return 'known';
  }

  async function check(): Promise<void> {
    unreachable = false;
    unreachable = (await refresh()) === 'silent';
  }

  onMount(() => {
    void check();
    return (): void => {
      open = false;
    };
  });

  /** The overview with what the server says now; without an answer the error page, whose retry leads back here. */
  async function backToOverview(signedOut?: FactorKey): Promise<void> {
    factor = undefined;
    await show({ kind: 'overview' });
    unreachable = (await refresh(signedOut)) === 'silent';
    await tick();
    heading?.focus();
  }

  /** What to say when no answer came: the server may have done it. */
  const LOST: Readonly<Record<Action, FactorKey>> = {
    enrol: 'factor.lostEnrol',
    codes: 'factor.lostCodes',
    off: 'factor.lostOff',
  };

  async function refused(result: Refused, action: Action): Promise<void> {
    switch (result.kind) {
      case 'step-up-needed':
        await show({ kind: 'step-up', action });
        return;
      case 'changed':
        say('factor.changed');
        await backToOverview();
        return;
      case 'last-factor':
        say('factor.lastFactor');
        await backToOverview();
        return;
      case 'signed-out': {
        const before = login;
        // Another tab may have renewed the session: then the overview is back, and the visitor can try again.
        await backToOverview('factor.signedOut');
        if (!unreachable && login === before) {
          say('factor.again');
        }
        return;
      }
      case 'unreachable':
        say(LOST[action]);
        await backToOverview('factor.signedOut');
        return;
      case 'fields':
        notice = () => failureText({ kind: 'refused' });
        return;
      case 'app-unavailable':
        // Not the text of the login: whoever sets the app up has no recovery code yet.
        say('factor.appUnavailable');
        return;
      case 'wait':
      case 'locked':
      case 'refused':
        notice = () => failureText(result);
        return;
      default:
        // A kind that is not handled would end in silence: this does not compile then.
        result satisfies never;
    }
  }

  async function perform(action: Action): Promise<void> {
    if (action === 'enrol') {
      const result = await startEnrolment(session);
      if (open) {
        await (result.kind === 'started'
          ? show({ kind: 'enrol', enrolment: result.enrolment })
          : refused(result, action));
      }
    } else if (action === 'codes') {
      const result = await renewCodes(session);
      if (open) {
        await (result.kind === 'codes'
          ? show({ kind: 'codes', codes: result.codes })
          : refused(result, action));
      }
    } else {
      const result = await turnOff(session);
      if (result.kind === 'off') {
        // Said even when the visitor has left the page: it happened.
        toast.ok(t(withPasskey ? 'factor.appOffDone' : 'factor.offDone'), { duration: 0 });
      }
      if (open) {
        await (result.kind === 'off' ? backToOverview() : refused(result, action));
      }
    }
  }

  async function run(action: Action): Promise<void> {
    if (working !== undefined) {
      return;
    }
    notice = undefined;
    working = action;
    await keepingFocus(async () => {
      await perform(action);
      working = undefined;
      await tick();
    });
  }

  async function confirm(code: string): Promise<boolean> {
    notice = undefined;
    uncertain = false;
    const result = await confirmEnrolment(session, code);
    if (!open) {
      if (result.kind === 'codes') {
        toast.warn(t('factor.codesNotSeen'), { duration: 0 });
      }
      return false;
    }
    if (result.kind === 'codes') {
      toast.ok(t('factor.onDone'), { duration: 0 });
      await show({ kind: 'codes', codes: result.codes });
    } else if (result.kind === 'fields') {
      return true;
    } else if (result.kind === 'unreachable') {
      // The step stays: when the code did not arrive, the same secret still works.
      say('factor.lostConfirm');
      uncertain = true;
    } else if (result.kind === 'changed') {
      say('factor.expired');
      await backToOverview();
    } else {
      await refused(result, 'enrol');
    }
    return false;
  }

  /** After a code without an answer: finds out whether the authenticator is active. */
  async function checkConfirm(): Promise<void> {
    if ((await refresh('factor.lostConfirmLogin')) !== 'known' || factor === undefined) {
      return;
    }
    if (factor.status === 'pending') {
      say('factor.notYet');
      // The button that was pressed goes away: on from the heading of the step.
      await show(phase);
      return;
    }
    say(factor.status === 'active' ? 'factor.codesNotSeen' : 'factor.expired');
    await show({ kind: 'overview' });
  }

  async function cancel(): Promise<void> {
    notice = undefined;
    await backToOverview();
  }

  /** The codes are saved. Whoever was sent here to set it up goes on to where they wanted to go. */
  function codesSaved(): void {
    if (held) {
      navigate(returnPath(query), { replace: true });
    } else {
      void cancel();
    }
  }

  async function signOut(): Promise<void> {
    notice = undefined;
    leaving = true;
    await keepingFocus(async () => {
      const result = await session.signOut('here');
      if (result.kind === 'unreachable' || result.kind === 'refused') {
        const key =
          result.kind === 'unreachable' ? 'account.signOutUnreachable' : 'account.signOutRefused';
        notice = () => t(key);
        leaving = false;
        await tick();
        return;
      }
      if (result.kind === 'signed-out') {
        // Said even when the visitor has left the page: they asked for it.
        toast.ok(t('account.signedOut'));
      }
      if (open) {
        navigate(LOGIN_PATH, { replace: true });
      }
    });
  }

  /** A page that goes into the back/forward cache comes back as it was: without the secret and the codes. */
  function forget(): void {
    if (phase.kind === 'enrol' || phase.kind === 'codes') {
      phase = { kind: 'overview' };
      notice = undefined;
    }
  }
</script>

<svelte:window
  onpagehide={forget}
  onpageshow={(event: PageTransitionEvent) => {
    if (event.persisted) {
      void check();
    }
  }}
/>

{#snippet signOutButton()}
  <div class="actions">
    <Button
      variant="secondary"
      loading={leaving}
      loadingLabel={t('factor.working')}
      onclick={() => void signOut()}
    >
      {t('account.signOut')}
    </Button>
  </div>
{/snippet}

{#if unreachable}
  <StatusMessage kind="alert" {message} />
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={factor === undefined && !locked}>
    <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
    <h1 class="page-title">{t('factor.title')}</h1>
    {#if locked}
      <h2 tabindex="-1" bind:this={heading}>{neededText('factor.lockedTitle')}</h2>
      <Locked />
      {@render signOutButton()}
    {:else if phase.kind === 'step-up'}
      {@const { action } = phase}
      <StepUp
        {session}
        {login}
        notify={(next: (() => string) | undefined) => {
          notice = next;
        }}
        onconfirmed={() => perform(action)}
        onsignedout={() => refused({ kind: 'signed-out' }, action)}
        oncancel={() => void cancel()}
      />
    {:else if phase.kind === 'enrol'}
      <h2 id={headingId} tabindex="-1" bind:this={heading}>{t('factor.enrolTitle')}</h2>
      <Enrol
        enrolment={phase.enrolment}
        labelledby={headingId}
        {uncertain}
        onsubmit={confirm}
        oncheck={() => void checkConfirm()}
        oncancel={() => void cancel()}
      />
    {:else if phase.kind === 'codes'}
      <h2 tabindex="-1" bind:this={heading}>{t('factor.codesTitle')}</h2>
      <Codes codes={phase.codes} {login} ondone={codesSaved} />
    {:else if phase.kind === 'ask'}
      {@const { action } = phase}
      {@const [title, what, button] = ASK[action === 'off' && withPasskey ? 'app-off' : action]}
      <h2 tabindex="-1" bind:this={heading}>{t(title)}</h2>
      <p>{t(what)}</p>
      {#if action === 'off' && factor?.required === true && !withPasskey}
        <Needed after until={factor.setUpUntil} />
      {/if}
      <div class="actions">
        <Button
          loading={working !== undefined}
          loadingLabel={t('factor.working')}
          onclick={() => void run(action)}
        >
          {t(button)}
        </Button>
        <Button variant="secondary" disabled={working !== undefined} onclick={() => void cancel()}>
          {t('factor.cancel')}
        </Button>
      </div>
    {:else if factor === undefined}
      <p>{t('factor.checking')}</p>
    {:else}
      <h2 tabindex="-1" bind:this={heading}>{t(titleOf(factor.status))}</h2>
      {#if factor.status === 'active' && factor.enabledAt !== undefined}
        <p>{t('factor.since', { date: i18n.date(factor.enabledAt, { dateStyle: 'medium' }) })}</p>
      {/if}
      {#if factor.status === 'active' || withPasskey}
        <p>{t('factor.codesLeft', { count: factor.codesLeft })}</p>
        {#if factor.codesLeft <= FEW_CODES}
          <p>{t('factor.fewCodes')}</p>
        {/if}
        {#if factor.failedAttempts > 0}
          <p>{t('factor.failed', { count: factor.failedAttempts })}</p>
        {/if}
        <div class="actions">
          <Button onclick={() => void show({ kind: 'ask', action: 'codes' })}>
            {t('factor.newCodes')}
          </Button>
          {#if factor.status === 'active'}
            <Button variant="secondary" onclick={() => void show({ kind: 'ask', action: 'off' })}>
              {t('factor.turnOff')}
            </Button>
          {/if}
        </div>
      {/if}
      {#if held}
        <Needed until={factor.setUpUntil} />
      {/if}
      {#if factor.status !== 'active'}
        <p>{t(offText(factor.status))}</p>
        <p>
          {t('factor.onEffect')}
          {#if withPasskey}{t('factor.appReplaces')}{/if}
        </p>
        <div class="actions">
          <Button
            variant={withPasskey ? 'secondary' : 'primary'}
            loading={working !== undefined}
            loadingLabel={t('factor.working')}
            onclick={() => void run('enrol')}
          >
            {t(factor.status === 'off' ? 'factor.setUp' : 'factor.startAgain')}
          </Button>
        </div>
      {/if}
      {#if held}
        <OtherWays next={returnPath(query)} />
        {@render signOutButton()}
      {/if}
    {/if}
    <StatusMessage kind="alert" {message} />
    {#if !held && !locked}
      <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
    {/if}
  </section>
{/if}

<style>
  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  p a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
