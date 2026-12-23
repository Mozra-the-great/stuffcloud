<script lang="ts">
  import { Input, Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import { t } from '../../i18n/pages/account.ts';
  import type { StepMethod } from '../answers.ts';
  import type { PasskeyTrouble } from '../ceremony.ts';
  import { changePassword, type PasswordResult } from '../changes.ts';
  import { failureText } from '../failure.ts';
  import { firstWrong, newPasswordErrors, type FieldErrors } from '../new-password.ts';
  import { readFeatures } from '../offers.ts';
  import { passkeyText } from '../passkey-text.ts';
  import { readWays, stepUpWithPasskey, UNKNOWN_WAYS } from '../passkey.ts';
  import { ACCOUNT_PATH, loginPath, PASSWORD_PATH } from '../paths.ts';
  import { sharedSession, type Failure, type SessionStore } from '../session.ts';
  import AccountForm from './AccountForm.svelte';
  import CodeStep from './CodeStep.svelte';
  import NewPassword from './NewPassword.svelte';

  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  const NAMES = ['current-password', 'new-password', 'repeat-password'] as const;

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-heading`;
  // svelte-ignore state_referenced_locally
  let view = $state.raw(session.view);
  let unreachable = $state(false);
  let step = $state<'form' | 'code'>('form');
  let method = $state<StepMethod | undefined>();
  // The server says that it wants a second factor, not which kinds the account has.
  let ways = $state.raw(UNKNOWN_WAYS);
  let prompt: AbortController | undefined;
  let current = $state('');
  let password = $state('');
  let repeated = $state('');
  let errors = $state.raw<FieldErrors>({});
  type Notice = 'code-wrong' | Failure | PasskeyTrouble;
  let notice = $state.raw<Notice | undefined>();
  let minimum = $state<number | undefined>();
  let open = true;

  const message = $derived(notice === undefined ? '' : textOf(notice));

  function textOf(reason: Notice): string {
    if (reason === 'code-wrong') {
      return t('password.codeWrong');
    }
    if (reason.kind === 'unreachable') {
      return t('password.uncertain');
    }
    if (
      reason.kind === 'prompt' ||
      reason.kind === 'passkey-refused' ||
      reason.kind === 'no-passkey' ||
      reason.kind === 'passkeys-off'
    ) {
      return passkeyText(reason, 'second-step');
    }
    const text = failureText(reason);
    return reason.kind === 'wait' && step === 'code' && method === 'totp'
      ? `${text} ${t('login.orRecovery')}`
      : text;
  }

  async function check(): Promise<void> {
    unreachable = false;
    const now = await session.read();
    if (!open) {
      return;
    }
    if (now === undefined) {
      unreachable = true;
    } else if (now.kind === 'signed-in') {
      view = now;
      ways = await readWays(session);
    } else {
      navigate(loginPath(PASSWORD_PATH), { replace: true });
    }
  }

  onMount(() => {
    void check();
    void readFeatures(session).then((features) => {
      minimum = features?.passwordMinLength;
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

  function edited(name: string): void {
    errors = { ...errors, [name]: undefined };
  }

  function checkFields(): string | undefined {
    errors = {
      ...(current === '' ? { 'current-password': 'password.currentMissing' as const } : {}),
      ...newPasswordErrors({ password, repeated }),
    };
    return firstWrong(NAMES, errors);
  }

  /** Shows the outcome; the field to go on in, when one was wrong. */
  function show(result: PasswordResult | PasskeyTrouble): string | undefined {
    if ('recoveryCodesLeft' in result && result.recoveryCodesLeft !== undefined) {
      toast.warn(t('login.codesLeft', { count: result.recoveryCodesLeft }), { duration: 0 });
    }
    if (result.kind === 'done') {
      // Said even when the visitor has left the page: it happened.
      toast.ok(t('password.done'), { duration: 0 });
    }
    if (!open) {
      return undefined;
    }
    switch (result.kind) {
      case 'done':
        navigate(ACCOUNT_PATH, { replace: true });
        return undefined;
      case 'signed-out':
        toast.warn(t('password.signedOut'), { duration: 0 });
        navigate(loginPath(PASSWORD_PATH), { replace: true });
        return undefined;
      case 'code-needed':
        step = 'code';
        method = ways.methods[0];
        return undefined;
      case 'code-wrong':
        notice = 'code-wrong';
        return undefined;
      case 'fields':
        step = 'form';
        return showFields(result.fields);
      case 'prompt':
      case 'passkey-refused':
      case 'no-passkey':
      case 'passkeys-off':
      case 'wait':
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
        notice = result;
        return undefined;
    }
  }

  function showFields(fields: ReadonlyMap<string, string>): string | undefined {
    if (fields.has('current_password')) {
      errors = { 'current-password': 'password.currentWrong' };
      current = '';
      return 'current-password';
    }
    if (fields.has('new_password')) {
      errors = { 'new-password': 'password.newInvalid' };
      password = '';
      repeated = '';
      return 'new-password';
    }
    notice = { kind: 'refused' };
    return undefined;
  }

  async function send(code?: string): Promise<PasswordResult> {
    notice = undefined;
    return changePassword(session, { current, next: password, code });
  }

  let form: HTMLElement | undefined = $state();
  /** The field that takes the focus when the form comes back in the place of the code step. */
  let pending = $state<string | undefined>();

  async function confirm(code: string): Promise<boolean> {
    const result = await send(code);
    goOn(show(result));
    return result.kind === 'code-wrong';
  }

  function goOn(wrong: string | undefined): void {
    if (wrong !== undefined || step === 'form') {
      pending = wrong ?? 'current-password';
    }
  }

  /** Confirms the session with a passkey in place of a code, then sends the change. */
  async function askPasskey(): Promise<void> {
    closePrompt();
    const mine = new AbortController();
    prompt = mine;
    notice = undefined;
    const result = await stepUpWithPasskey(session, mine.signal);
    // The visitor has chosen another way: nothing is sent behind their back.
    if (prompt !== mine) {
      return;
    }
    prompt = undefined;
    goOn(show(result.kind === 'confirmed' ? await send() : result));
  }

  $effect(() => {
    if (step === 'form' && pending !== undefined && form !== undefined) {
      form.querySelector<HTMLInputElement>(`input[name="${pending}"]`)?.focus();
      pending = undefined;
    }
  });
</script>

{#if unreachable}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={view.kind !== 'signed-in'}>
    <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
    <h1 class="page-title" id={headingId}>{t('password.title')}</h1>
    {#if view.kind !== 'signed-in'}
      <p>{t('account.checking')}</p>
    {:else}
      {#if step === 'form'}
        <p>{t('password.effect')}</p>
        <div class="form" bind:this={form}>
          <AccountForm
            labelledby={headingId}
            submit={t('password.submit')}
            working={t('password.working')}
            check={checkFields}
            send={async () => show(await send())}
          >
            <!-- For password managers only: whose password this is. -->
            <input
              type="text"
              name="username"
              autocomplete="username"
              value={view.login}
              readonly
              hidden
            />
            <Input
              label={t('password.current')}
              type="password"
              name="current-password"
              autocomplete="current-password"
              error={errors['current-password'] === undefined ? '' : t(errors['current-password'])}
              oninput={() => {
                edited('current-password');
              }}
              bind:value={current}
            />
            <NewPassword {minimum} bind:password bind:repeated {errors} onedit={edited} />
          </AccountForm>
        </div>
      {:else}
        <div class="form">
          <CodeStep
            working={t('password.working')}
            methods={ways.methods}
            bind:method
            onsubmit={confirm}
            onpasskey={askPasskey}
            onrestart={() => {
              closePrompt();
              notice = undefined;
              pending = 'current-password';
              step = 'form';
            }}
            onswitch={() => {
              closePrompt();
              notice = undefined;
            }}
          />
          {#if ways.passkey === 'insecure' || ways.passkey === 'unsupported'}
            <p>{passkeyText({ kind: 'prompt', problem: ways.passkey }, 'second-step')}</p>
          {/if}
        </div>
      {/if}
      <StatusMessage kind="alert" {message} />
      <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
    {/if}
  </section>
{/if}

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  .form {
    width: 100%;
    max-width: var(--sc-form-width);
  }

  p a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
