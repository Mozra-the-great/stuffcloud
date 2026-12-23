<script lang="ts">
  import { Button, Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t, type AccountKey } from '../../i18n/pages/account.ts';
  import { keepingFocus } from '../focus.ts';
  import { readSecondFactor, type SecondFactor } from '../second-factor/second-factor.ts';
  import { readProfile, type Profile } from '../offers.ts';
  import {
    ACCOUNT_PATH,
    ADMIN_PATH,
    LOGIN_PATH,
    loginPath,
    PASSWORD_PATH,
    SECOND_FACTOR_PATH,
  } from '../paths.ts';
  import { sharedSession, type SessionStore, type SignOutResult } from '../session.ts';

  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Scope = 'here' | 'everywhere';

  const navigate = getNavigate();
  const uid = $props.id();
  const hintId = `${uid}-hint`;
  // svelte-ignore state_referenced_locally
  let view = $state.raw(session.view);
  let profile = $state.raw<Profile | undefined>();
  let factor = $state.raw<SecondFactor | undefined>();
  let profileMissing = $state(false);
  let unreachable = $state(false);
  let working = $state<Scope | undefined>();
  let failure = $state<'unreachable' | 'refused' | undefined>();
  let open = true;

  const message = $derived(
    failure === undefined
      ? ''
      : failure === 'unreachable'
        ? t('account.signOutUnreachable')
        : t('account.signOutRefused'),
  );

  async function check(): Promise<void> {
    unreachable = false;
    const now = await session.read();
    if (!open || working !== undefined) {
      return;
    }
    if (now === undefined) {
      unreachable = true;
    } else if (now.kind === 'signed-in') {
      view = now;
      const [found, second] = await Promise.all([readProfile(session), readSecondFactor(session)]);
      profile = found;
      profileMissing = found === undefined;
      factor = second;
    } else {
      navigate(loginPath(ACCOUNT_PATH), { replace: true });
    }
  }

  onMount(() => {
    void check();
    return (): void => {
      open = false;
    };
  });

  const ROLES: Readonly<Record<Profile['role'], AccountKey>> = {
    user: 'account.role.user',
    moderator: 'account.role.moderator',
    admin: 'account.role.admin',
  };

  function factorText({ status, codesLeft }: SecondFactor): string {
    switch (status) {
      case 'off':
        return t('account.factorOff');
      case 'pending':
        return t('account.factorPending');
      case 'active':
        return t('account.factorOn', { count: codesLeft });
    }
  }

  function day(time: string): string {
    return i18n.date(new Date(time), { dateStyle: 'medium' });
  }

  function report(result: Extract<SignOutResult, { kind: 'signed-out' | 'no-session' }>): void {
    if (result.kind === 'no-session') {
      toast.warn(t('account.noSession'), { duration: 0 });
    } else if (result.ended === undefined) {
      toast.ok(t('account.signedOut'));
    } else {
      toast.ok(t('account.signedOutEverywhere', { count: result.ended }));
    }
  }

  async function signOut(scope: Scope): Promise<void> {
    failure = undefined;
    working = scope;
    await keepingFocus(async () => {
      const result = await session.signOut(scope);
      if (result.kind === 'signed-out' || result.kind === 'no-session') {
        // Said even when the visitor has left the page: they asked for it.
        report(result);
        if (open) {
          navigate(LOGIN_PATH, { replace: true });
        }
        return;
      }
      failure = result.kind;
      working = undefined;
      await tick();
    });
  }
</script>

{#if unreachable}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={view.kind !== 'signed-in'}>
    <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
    <h1 class="page-title">{t('account.title')}</h1>
    {#if view.kind === 'signed-in'}
      <dl>
        <dt>{t('account.signedInAs')}</dt>
        <dd>{view.login}</dd>
        {#if profile !== undefined}
          <dt>{t('account.email')}</dt>
          <dd>{profile.email ?? t('account.noEmail')}</dd>
          <dt>{t('account.role')}</dt>
          <dd>{t(ROLES[profile.role])}</dd>
          <dt>{t('account.created')}</dt>
          <dd>{day(profile.created_at)}</dd>
        {/if}
        {#if profile?.has_password === true && factor !== undefined}
          <dt>{t('account.factor')}</dt>
          <dd>{factorText(factor)}</dd>
        {/if}
        {#if view.since !== undefined}
          <dt>{t('account.since')}</dt>
          <dd>{i18n.date(view.since, { dateStyle: 'medium', timeStyle: 'short' })}</dd>
        {/if}
      </dl>
      {#if profileMissing}
        <p class="hint">{t('account.profileMissing')}</p>
      {/if}
      {#if profile?.has_password === true}
        <p class="hint"><a href={PASSWORD_PATH}>{t('account.changePassword')}</a></p>
        <p class="hint"><a href={SECOND_FACTOR_PATH}>{t('account.manageFactor')}</a></p>
      {/if}
      {#if profile?.role === 'admin'}
        <p class="hint"><a href={ADMIN_PATH}>{t('account.admin')}</a></p>
      {/if}
      <div class="actions">
        <Button
          loading={working === 'here'}
          loadingLabel={t('account.signingOut')}
          disabled={working !== undefined}
          onclick={() => void signOut('here')}
        >
          {t('account.signOut')}
        </Button>
        <Button
          variant="secondary"
          aria-describedby={hintId}
          loading={working === 'everywhere'}
          loadingLabel={t('account.signingOut')}
          disabled={working !== undefined}
          onclick={() => void signOut('everywhere')}
        >
          {t('account.signOutEverywhere')}
        </Button>
      </div>
      <p class="hint" id={hintId}>{t('account.everywhereHint')}</p>
      <StatusMessage kind="alert" {message} />
    {:else}
      <p class="hint">{t('account.checking')}</p>
    {/if}
  </section>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--k-space-2) var(--k-space-5);
    margin: 0;
  }

  dt {
    color: var(--k-fg-muted);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  .hint {
    margin: 0;
    max-width: var(--k-prose-measure);
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }

  p a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
