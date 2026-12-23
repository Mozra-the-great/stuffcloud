<script lang="ts">
  import { Button, Input, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import { t } from '../../i18n/pages/second-factor.ts';
  import type { CodeMethod } from '../answers.ts';
  import { failureText } from '../failure.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import CodeStep from '../pages/CodeStep.svelte';
  import type { SessionStore } from '../session.ts';
  import { stepUp } from '../step-up.ts';

  /**
   * Asks for the password again, and for a code when the account has a second factor, before a change the
   * server takes only from a session that has just confirmed them.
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

  // The server says that it wants a code, not which kind: both are offered.
  const METHODS: readonly CodeMethod[] = ['totp', 'recovery_code'];

  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let box: HTMLElement | undefined = $state();
  let password = $state('');
  let error = $state<'password.currentMissing' | 'password.currentWrong' | undefined>();
  let step = $state<'password' | 'code'>('password');
  let method = $state<CodeMethod | undefined>();
  let open = true;

  function focusPassword(): void {
    box?.querySelector<HTMLInputElement>('input[name="current-password"]')?.focus();
  }

  // The step takes the place of a button the visitor has pressed: they go on in its field.
  onMount(() => {
    focusPassword();
    return (): void => {
      open = false;
    };
  });

  async function backToPassword(): Promise<void> {
    step = 'password';
    await tick();
    focusPassword();
  }

  /** Sends what was typed; `true` when the code was wrong. */
  async function confirm(code?: string): Promise<boolean> {
    notify(undefined);
    const result = await stepUp(session, password, code);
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
        method = METHODS[0];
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
      case 'locked':
      case 'app-unavailable':
      case 'unreachable':
      case 'refused':
        notify(() => failureText(result));
        return false;
    }
  }
</script>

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
  {:else}
    <CodeStep
      working={t('factor.working')}
      methods={METHODS}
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
    max-width: var(--sc-form-width);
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
