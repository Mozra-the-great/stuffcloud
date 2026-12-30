<script lang="ts">
  import { Button, Input, Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import type { RouteProps } from '../../app/router/router.svelte.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t, type PasskeysKey } from '../../i18n/pages/passkeys.ts';
  import type { PasskeyTrouble } from '../ceremony.ts';
  import Needed from '../factor-needed/Needed.svelte';
  import { failureText } from '../failure.ts';
  import { keepingFocus } from '../focus.ts';
  import { readFeatures } from '../offers.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import { passkeyText } from '../passkey-text.ts';
  import {
    ACCOUNT_PATH,
    loginPath,
    PASSKEYS_PATH,
    returnPath,
    SECOND_FACTOR_PATH,
    withNext,
  } from '../paths.ts';
  import Codes from '../second-factor/Codes.svelte';
  import { readSecondFactor, type Refused } from '../second-factor/second-factor.ts';
  import StepUp from '../second-factor/StepUp.svelte';
  import { loginOf, sharedSession, type SessionStore } from '../session.ts';
  import { passkeyObstacle } from '../webauthn.ts';
  import {
    addPasskey,
    readPasskeys,
    removePasskey,
    renamePasskey,
    startRegistration,
    stateText,
    type AddResult,
    type Passkey,
    type Registration,
  } from './passkeys.ts';

  interface Props extends RouteProps {
    session?: SessionStore;
  }

  let { query, session = sharedSession() }: Props = $props();

  /** What may need a confirmed session first. */
  type Action =
    { readonly kind: 'add' } | { readonly kind: 'rename' | 'remove'; readonly passkey: Passkey };

  /** What the page shows. The recovery codes are in here and nowhere else, so leaving the step drops them. */
  type Phase =
    | { readonly kind: 'overview' }
    | { readonly kind: 'step-up'; readonly action: Action }
    | { readonly kind: 'add' }
    | { readonly kind: 'rename'; readonly passkey: Passkey }
    | { readonly kind: 'ask'; readonly passkey: Passkey }
    | { readonly kind: 'codes'; readonly codes: readonly string[] };

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-step`;
  let login = $state('');
  let passkeys = $state.raw<readonly Passkey[] | undefined>();
  /** Whether the account has an authenticator app: then a passkey is not its only second factor. */
  let app = $state(false);
  /** The server asks a second factor of this account (ADR 0077). */
  let required = $state(false);
  /** Until when it has time for one, or would have without the last one (ADR 0080). */
  let until = $state.raw<Date | undefined>();
  /** It has none, so a passkey is what it needs to go on. */
  let held = $state(false);
  /** Whether the instance can have passkeys at its address; `true` until it says no. */
  let possible = $state(true);
  let phase = $state.raw<Phase>({ kind: 'overview' });
  let registration: Registration | undefined;
  let name = $state('');
  let nameError = $state<'passkeys.nameMissing' | 'passkeys.nameInvalid' | undefined>();
  let working = $state(false);
  let unreachable = $state(false);
  // A function, so that the text follows the language of the page.
  let notice = $state.raw<(() => string) | undefined>();
  let heading: HTMLElement | undefined = $state();
  let prompt: AbortController | undefined;
  let open = true;
  /** Asked again after every answer: the visitor may have left meanwhile. */
  const closed = (): boolean => !open;

  const message = $derived(notice?.() ?? '');
  const obstacle = $derived.by((): PasskeyTrouble | undefined => {
    if (!possible) {
      return { kind: 'passkeys-off' };
    }
    const problem = passkeyObstacle();
    return problem === undefined ? undefined : { kind: 'prompt', problem };
  });

  function say(key: PasskeysKey): void {
    notice = () => t(key);
  }

  function closePrompt(): void {
    prompt?.abort();
    prompt = undefined;
  }

  /** Shows another step and puts the focus on its heading (the step-up takes it into its field). */
  async function show(next: Phase): Promise<void> {
    phase = next;
    await tick();
    heading?.focus();
  }

  /**
   * Asks who is signed in and which passkeys there are. `gone`: the page is closed, or there is no session
   * and the login page follows, with `signedOut` as the reason; `silent`: there is no usable answer.
   */
  async function refresh(signedOut?: PasskeysKey): Promise<'known' | 'silent' | 'gone'> {
    const view = await session.read();
    if (closed()) {
      return 'gone';
    }
    if (view === undefined) {
      return 'silent';
    }
    const signedIn = loginOf(view);
    // The page of the login leads on to the one that says why an account is locked (ADR 0080).
    if (signedIn === undefined || view.kind === 'factor-overdue') {
      if (signedOut !== undefined) {
        toast.warn(t(signedOut), { duration: 0 });
      }
      navigate(loginPath(PASSKEYS_PATH), { replace: true });
      return 'gone';
    }
    const [found, factor] = await Promise.all([readPasskeys(session), readSecondFactor(session)]);
    if (closed()) {
      return 'gone';
    }
    if (found === undefined || factor === undefined) {
      return 'silent';
    }
    login = signedIn;
    held = view.kind === 'factor-missing';
    required = factor.required;
    until = factor.setUpUntil;
    passkeys = found;
    app = factor.status === 'active';
    return 'known';
  }

  async function check(): Promise<void> {
    unreachable = false;
    unreachable = (await refresh()) === 'silent';
  }

  onMount(() => {
    void check();
    void readFeatures(session).then((features) => {
      possible = features?.passkeys !== false;
    });
    return (): void => {
      open = false;
      closePrompt();
    };
  });

  /** The list as the server has it now; without an answer the error page, whose retry leads back here. */
  async function backToOverview(signedOut?: PasskeysKey): Promise<void> {
    closePrompt();
    registration = undefined;
    passkeys = undefined;
    await show({ kind: 'overview' });
    unreachable = (await refresh(signedOut)) === 'silent';
    await tick();
    heading?.focus();
  }

  /** `lost`: what to say when no answer came; the server may have done it. */
  async function refused(result: Refused, action: Action, lost: PasskeysKey): Promise<void> {
    switch (result.kind) {
      case 'step-up-needed':
        await show({ kind: 'step-up', action });
        return;
      case 'changed':
        say('passkeys.changed');
        await backToOverview();
        return;
      case 'last-factor':
        say('factor.lastFactor');
        await backToOverview();
        return;
      case 'provider-only':
        say('factor.providerOnly');
        await backToOverview();
        return;
      case 'signed-out': {
        const before = login;
        // Another tab may have renewed the session: then the list is back, and the visitor can try again.
        await backToOverview('passkeys.signedOut');
        if (!unreachable && login === before) {
          say('factor.again');
        }
        return;
      }
      case 'unreachable':
        say(lost);
        await backToOverview(
          lost === 'passkeys.lostAdd' ? 'passkeys.lostAddLogin' : 'passkeys.signedOut',
        );
        return;
      case 'fields':
        notice = () => failureText({ kind: 'refused' });
        return;
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'refused':
        notice = () => failureText(result);
        return;
      default:
        // A kind that is not handled would end in silence: this does not compile then.
        result satisfies never;
    }
  }

  const ADD: Action = { kind: 'add' };

  /**
   * Starts a registration before the name is asked for: the prompt of the browser then follows the press of
   * the button at once, which some browsers insist on.
   */
  async function start(): Promise<void> {
    const result = await startRegistration(session);
    if (closed()) {
      return;
    }
    switch (result.kind) {
      case 'started':
        registration = result.registration;
        await show({ kind: 'add' });
        return;
      case 'limit':
        say('passkeys.limit');
        await backToOverview();
        return;
      case 'passkeys-off':
        notice = () => passkeyText(result, 'add');
        await backToOverview();
        return;
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
      case 'signed-out':
      case 'changed':
      case 'last-factor':
      case 'provider-only':
      case 'fields':
      case 'step-up-needed':
        await refused(result, ADD, 'passkeys.lostStart');
    }
  }

  async function remove(passkey: Passkey): Promise<void> {
    const result = await removePasskey(session, passkey);
    if (result.kind === 'removed') {
      // Said even when the visitor has left the page: it happened.
      toast.ok(t('passkeys.removeDone'), { duration: 0 });
    }
    if (closed()) {
      return;
    }
    switch (result.kind) {
      case 'removed':
        await backToOverview();
        return;
      case 'last-way':
        say('passkeys.lastWay');
        await backToOverview();
        return;
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
      case 'signed-out':
      case 'changed':
      case 'last-factor':
      case 'provider-only':
      case 'fields':
      case 'step-up-needed':
        await refused(result, { kind: 'remove', passkey }, 'passkeys.lostRemove');
    }
  }

  async function perform(action: Action): Promise<void> {
    switch (action.kind) {
      case 'add':
        await start();
        return;
      case 'rename':
        await rename(action.passkey);
        return;
      case 'remove':
        await remove(action.passkey);
    }
  }

  async function run(action: Action): Promise<void> {
    if (working) {
      return;
    }
    notice = undefined;
    working = true;
    await keepingFocus(async () => {
      await perform(action);
      working = false;
      await tick();
    });
  }

  function checkName(): string | undefined {
    nameError = name.trim() === '' ? 'passkeys.nameMissing' : undefined;
    return nameError === undefined ? undefined : 'passkey-name';
  }

  /** Makes the passkey and adds it; the field to go on in, when the name was not taken. */
  async function add(): Promise<string | undefined> {
    notice = undefined;
    closePrompt();
    const mine = new AbortController();
    prompt = mine;
    const result = await addPasskey(session, registration, name.trim(), mine.signal);
    if (closed()) {
      if (result.kind === 'added') {
        // It happened, and nobody has seen the codes.
        if (result.codes.length > 0) {
          toast.warn(t('passkeys.codesNotSeen'), { duration: 0 });
        } else {
          toast.ok(t('passkeys.addDone'), { duration: 0 });
        }
      }
      return undefined;
    }
    // "Cancel" has closed the prompt; what the server has done all the same is shown.
    if (prompt !== mine && result.kind === 'prompt') {
      return undefined;
    }
    prompt = undefined;
    const field = await showAdded(result);
    if (result.orphan === true) {
      sayOrphan(notice);
    }
    return field;
  }

  /** Adds to what is said that the device has a passkey nobody knows. */
  function sayOrphan(said: (() => string) | undefined): void {
    notice = () => `${said?.() ?? ''} ${t('passkeys.orphan')}`.trim();
  }

  async function showAdded(result: AddResult): Promise<string | undefined> {
    if (result.kind === 'added' || result.orphan !== undefined) {
      registration = undefined;
    }
    switch (result.kind) {
      case 'added':
        name = '';
        toast.ok(t('passkeys.addDone'), { duration: 0 });
        if (result.codes.length > 0) {
          await show({ kind: 'codes', codes: result.codes });
        } else {
          await backToOverview();
        }
        return undefined;
      case 'name-refused':
        nameError = 'passkeys.nameInvalid';
        return 'passkey-name';
      case 'passkey-refused':
      case 'prompt':
      case 'no-passkey':
        notice = () => passkeyText(result, 'add');
        return undefined;
      case 'passkeys-off':
        notice = () => passkeyText(result, 'add');
        await backToOverview();
        return undefined;
      case 'limit':
        say('passkeys.limit');
        await backToOverview();
        return undefined;
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
      case 'signed-out':
      case 'changed':
      case 'last-factor':
      case 'provider-only':
      case 'fields':
      case 'step-up-needed':
        await refused(result, ADD, 'passkeys.lostAdd');
        return undefined;
    }
  }

  /** Gives the passkey the name in the field, which stays there while the session is confirmed. */
  async function rename(passkey: Passkey): Promise<string | undefined> {
    notice = undefined;
    const result = await renamePasskey(session, passkey, name.trim());
    if (result.kind === 'renamed') {
      toast.ok(t('passkeys.renameDone'));
    }
    if (closed()) {
      return undefined;
    }
    switch (result.kind) {
      case 'renamed':
        name = '';
        await backToOverview();
        return undefined;
      case 'name-refused':
        if (phase.kind !== 'rename') {
          await show({ kind: 'rename', passkey });
        }
        nameError = 'passkeys.nameInvalid';
        return 'passkey-name';
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
      case 'signed-out':
      case 'changed':
      case 'last-factor':
      case 'provider-only':
      case 'fields':
      case 'step-up-needed':
        await refused(result, { kind: 'rename', passkey }, 'passkeys.lostRename');
        return undefined;
    }
  }

  async function ask(next: Phase, called = ''): Promise<void> {
    notice = undefined;
    nameError = undefined;
    name = called;
    await show(next);
  }

  async function cancel(): Promise<void> {
    notice = undefined;
    name = '';
    nameError = undefined;
    await backToOverview();
  }

  /** The codes are saved. Whoever came here because of the demand goes on to where they wanted to go. */
  function codesSaved(): void {
    if (held) {
      navigate(returnPath(query), { replace: true });
    } else {
      void cancel();
    }
  }

  /** A page that goes into the back/forward cache comes back as it was: without the codes and without a prompt. */
  function forget(): void {
    closePrompt();
    if (phase.kind === 'codes' || phase.kind === 'add') {
      phase = { kind: 'overview' };
      registration = undefined;
      notice = undefined;
    }
  }

  /** With the time: somebody who added a passkey minutes after its owner must not look like them. */
  function moment(time: Date): string {
    return i18n.date(time, { dateStyle: 'medium', timeStyle: 'short' });
  }

  function dates({ added, used }: Passkey): string {
    const last =
      used === undefined ? t('passkeys.notUsed') : t('passkeys.used', { date: moment(used) });
    return `${t('passkeys.added', { date: moment(added) })}, ${last}.`;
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

{#snippet nameField()}
  <Input
    label={t('passkeys.name')}
    hint={t('passkeys.nameHint')}
    name="passkey-name"
    autocomplete="off"
    error={nameError === undefined ? '' : t(nameError)}
    oninput={() => {
      nameError = undefined;
    }}
    bind:value={name}
  />
{/snippet}

{#snippet cancelButton()}
  <Button variant="ghost" onclick={() => void cancel()}>{t('factor.cancel')}</Button>
{/snippet}

{#if unreachable}
  <StatusMessage kind="alert" {message} />
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={passkeys === undefined}>
    <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
    <h1 class="page-title">{t('passkeys.title')}</h1>
    {#if phase.kind === 'step-up'}
      {@const { action } = phase}
      <StepUp
        {session}
        {login}
        notify={(next: (() => string) | undefined) => {
          notice = next;
        }}
        onconfirmed={() => perform(action)}
        onsignedout={() => refused({ kind: 'signed-out' }, action, 'passkeys.lostStart')}
        oncancel={() => void cancel()}
      />
    {:else if phase.kind === 'add'}
      <h2 id={headingId} tabindex="-1" bind:this={heading}>{t('passkeys.add')}</h2>
      <p>{t('passkeys.addWhat')}</p>
      {#if !app && passkeys?.length === 0}
        <p>{t('passkeys.addFirst')}</p>
      {/if}
      <p>{t('passkeys.addEffect')}</p>
      <AccountForm
        labelledby={headingId}
        submit={t('passkeys.create')}
        working={t('passkey.waiting')}
        check={checkName}
        send={add}
      >
        {@render nameField()}
      </AccountForm>
      {@render cancelButton()}
    {:else if phase.kind === 'rename'}
      {@const { passkey } = phase}
      <h2 id={headingId} tabindex="-1" bind:this={heading}>{t('passkeys.renameTitle')}</h2>
      <AccountForm
        labelledby={headingId}
        submit={t('passkeys.renameSubmit')}
        working={t('factor.working')}
        check={checkName}
        send={() => rename(passkey)}
      >
        {@render nameField()}
      </AccountForm>
      {@render cancelButton()}
    {:else if phase.kind === 'codes'}
      <h2 tabindex="-1" bind:this={heading}>{t('factor.codesTitle')}</h2>
      <Codes codes={phase.codes} {login} ondone={codesSaved} />
    {:else if phase.kind === 'ask'}
      {@const { passkey } = phase}
      <h2 tabindex="-1" bind:this={heading}>{t('passkeys.askRemove', { name: passkey.name })}</h2>
      <p>{t('passkeys.askRemoveWhat')}</p>
      {#if !app && passkeys?.length === 1}
        {#if required}
          <Needed after {until} />
        {:else}
          <p>{t('passkeys.askRemoveLast')}</p>
        {/if}
      {/if}
      <div class="actions">
        <Button
          loading={working}
          loadingLabel={t('factor.working')}
          onclick={() => void run({ kind: 'remove', passkey })}
        >
          {t('passkeys.remove')}
        </Button>
        <Button variant="secondary" disabled={working} onclick={() => void cancel()}>
          {t('factor.cancel')}
        </Button>
      </div>
    {:else if passkeys === undefined}
      <p>{t('passkeys.checking')}</p>
    {:else}
      <h2 id={headingId} tabindex="-1" bind:this={heading}>
        {t(passkeys.length === 0 ? 'passkeys.none' : 'passkeys.yours')}
      </h2>
      {#if held}
        <Needed {until} />
      {/if}
      <p>{t('passkeys.what')}</p>
      {#if passkeys.length > 0}
        <ul aria-labelledby={headingId}>
          {#each passkeys as passkey (passkey.id)}
            <li>
              <h3>{passkey.name}</h3>
              <p>{dates(passkey)}</p>
              <p>
                {t(stateText(passkey, window.location.hostname), { host: passkey.host })}
              </p>
              <div class="actions">
                <Button
                  variant="secondary"
                  aria-label={t('passkeys.renameOne', { name: passkey.name })}
                  onclick={() => void ask({ kind: 'rename', passkey }, passkey.name)}
                >
                  {t('passkeys.rename')}
                </Button>
                <Button
                  variant="secondary"
                  aria-label={t('passkeys.removeOne', { name: passkey.name })}
                  onclick={() => void ask({ kind: 'ask', passkey })}
                >
                  {t('passkeys.remove')}
                </Button>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
      {#if obstacle === undefined}
        <div class="actions">
          <Button
            loading={working}
            loadingLabel={t('factor.working')}
            onclick={() => void run(ADD)}
          >
            {t('passkeys.add')}
          </Button>
        </div>
      {:else}
        <p>
          {t('passkeys.addOffer')}
          {passkeyText(obstacle, 'add')}
        </p>
      {/if}
    {/if}
    <StatusMessage kind="alert" {message} />
    {#if held}
      <p>
        <a href={withNext(SECOND_FACTOR_PATH, returnPath(query))}>{t('passkeys.toFactor')}</a>
      </p>
    {:else}
      <p><a href={SECOND_FACTOR_PATH}>{t('passkeys.toFactor')}</a></p>
      <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
    {/if}
  </section>
{/if}

<style>
  h2,
  h3,
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  h3 {
    font-size: var(--k-text-md);
    font-weight: 500;
  }

  p {
    max-width: var(--k-prose-measure);
  }

  p a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-6);
    margin: 0;
    padding: 0;
    list-style: none;
    width: 100%;
    max-width: var(--k-width-content);
  }

  li {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
