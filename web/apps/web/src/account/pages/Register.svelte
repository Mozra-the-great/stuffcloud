<script lang="ts">
  import { Input, Mascot, StatusMessage } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import { t, type AccountKey } from '../../i18n/pages/account.ts';
  import { register, type RegisterResult } from '../changes.ts';
  import { failureText } from '../failure.ts';
  import { takeSecret } from '../fragment.ts';
  import { firstWrong, newPasswordErrors, type FieldErrors } from '../new-password.ts';
  import { readFeatures, signupMode, type SignupMode } from '../offers.ts';
  import { pathAfterSignIn } from '../factor-needed/path.ts';
  import { ACCOUNT_PATH, LOGIN_PATH } from '../paths.ts';
  import { sharedSession, type SessionStore } from '../session.ts';
  import AccountForm from './AccountForm.svelte';
  import NewPassword from './NewPassword.svelte';

  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Notice = 'broken' | 'used' | Exclude<RegisterResult, { kind: 'signed-in' | 'fields' }>;

  const NAMES = ['username', 'email', 'new-password', 'repeat-password'] as const;

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let mode = $state<SignupMode | undefined>();
  let unreachable = $state(false);
  // In memory only: `takeSecret` has removed it from the address.
  let invitation = $state.raw<string | undefined>();
  let notice = $state.raw<Notice | undefined>();
  let login = $state('');
  let email = $state('');
  let password = $state('');
  let repeated = $state('');
  let errors = $state.raw<FieldErrors>({});
  let minimum = $state<number | undefined>();
  let open = true;

  const offered = $derived(mode === 'open' || (mode === 'invite-only' && invitation !== undefined));
  const message = $derived(notice === undefined ? '' : textOf(notice));

  function textOf(reason: Notice): string {
    if (reason === 'broken') {
      return t('register.linkBroken');
    }
    if (reason === 'used') {
      return t('register.linkUsed');
    }
    switch (reason.kind) {
      case 'closed':
        return t('register.closedNow');
      case 'unreachable':
        return t('register.unreachable');
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'refused':
        return failureText(reason);
    }
  }

  function readLink(): void {
    const link = takeSecret('invitation');
    if (link.kind !== 'none') {
      invitation = link.kind === 'secret' ? link.value : undefined;
      notice = link.kind === 'broken' ? 'broken' : undefined;
    }
  }
  // Before anything else of the page runs, so that the address has it for as short as possible.
  readLink();

  async function check(): Promise<void> {
    unreachable = false;
    const now = await signupMode(session);
    if (open) {
      mode = now;
      unreachable = now === undefined;
    }
  }

  onMount(() => {
    void check();
    void readFeatures(session).then((features) => {
      minimum = features?.passwordMinLength;
    });
    return (): void => {
      open = false;
    };
  });

  function errorOf(name: string): string {
    const key = errors[name];
    return key === undefined ? '' : t(key);
  }

  function edited(name: string): void {
    errors = { ...errors, [name]: undefined };
  }

  function checkFields(): string | undefined {
    errors = {
      ...(login.trim() === '' ? { username: 'register.loginMissing' as const } : {}),
      ...(email.trim() === '' ? { email: 'register.emailMissing' as const } : {}),
      ...newPasswordErrors({ password, repeated }),
    };
    return firstWrong(NAMES, errors);
  }

  /** The texts for the fields the server names; `undefined` when it names none of this form. */
  function fieldErrors(fields: ReadonlyMap<string, string>): FieldErrors {
    const found: Partial<Record<string, AccountKey>> = {};
    const name = fields.get('login');
    if (name !== undefined) {
      found['username'] = name === 'taken' ? 'register.loginTaken' : 'register.loginInvalid';
    }
    const address = fields.get('email');
    if (address !== undefined) {
      found['email'] = address === 'taken' ? 'register.emailTaken' : 'register.emailInvalid';
    }
    if (fields.has('password')) {
      found['new-password'] = 'password.newInvalid';
    }
    return found;
  }

  async function send(): Promise<string | undefined> {
    notice = undefined;
    const result = await register(session, {
      login: login.trim(),
      email: email.trim(),
      password,
      invitation,
    });
    if (!open) {
      return undefined;
    }
    if (result.kind === 'signed-in') {
      navigate(pathAfterSignIn(session.view, ACCOUNT_PATH), { replace: true });
      return undefined;
    }
    if (result.kind !== 'fields') {
      notice = result;
      return undefined;
    }
    if (result.fields.has('invitation')) {
      invitation = undefined;
      notice = 'used';
      return undefined;
    }
    errors = fieldErrors(result.fields);
    const wrong = firstWrong(NAMES, errors);
    if (wrong === undefined) {
      notice = { kind: 'refused' };
    } else if (wrong === 'new-password') {
      password = '';
      repeated = '';
    }
    return wrong;
  }
</script>

<!-- Another invitation link opened in this tab changes the fragment only: the page is not loaded again. -->
<svelte:window onhashchange={readLink} />

{#if unreachable}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={mode === undefined}>
    <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
    <h1 class="page-title" id={headingId}>{t('register.title')}</h1>
    {#if offered}
      <AccountForm
        labelledby={headingId}
        submit={t('register.submit')}
        working={t('register.working')}
        check={checkFields}
        {send}
      >
        <Input
          label={t('register.login')}
          hint={t('register.loginHint')}
          keepHint
          name="username"
          autocomplete="username"
          autocapitalize="none"
          spellcheck={false}
          error={errorOf('username')}
          oninput={() => {
            edited('username');
          }}
          bind:value={login}
        />
        <Input
          label={t('register.email')}
          type="email"
          name="email"
          autocomplete="email"
          error={errorOf('email')}
          oninput={() => {
            edited('email');
          }}
          bind:value={email}
        />
        <NewPassword {minimum} bind:password bind:repeated {errors} onedit={edited} />
      </AccountForm>
    {:else if mode === undefined}
      <p>{t('register.checking')}</p>
    {:else}
      <p>{mode === 'oidc-only' ? t('register.closed') : t('register.inviteOnly')}</p>
    {/if}
    <StatusMessage kind="alert" {message} />
    <p><a href={LOGIN_PATH}>{t('register.haveAccount')}</a></p>
  </section>
{/if}

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  p a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
