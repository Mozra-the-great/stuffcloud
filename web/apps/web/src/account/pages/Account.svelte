<script lang="ts">
  import { Button, Checkbox, Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t, type AccountKey } from '../../i18n/pages/account.ts';
  import { keepingFocus } from '../focus.ts';
  import { readSecondFactor, type SecondFactor } from '../second-factor/second-factor.ts';
  import {
    readFeatures,
    readProfile,
    readSiteLimit,
    type Profile,
    type SiteLimit,
  } from '../offers.ts';
  import {
    ACCOUNT_PATH,
    ADMIN_PATH,
    DATA_PATH,
    LINKS_PATH,
    LOGIN_PATH,
    loginPath,
    PASSKEYS_PATH,
    PASSWORD_PATH,
    SECOND_FACTOR_PATH,
    SESSIONS_PATH,
    TOKENS_PATH,
    TEXTS_PATH,
    UPLOAD_PATH,
    USAGE_PATH,
  } from '../paths.ts';
  import { readSignInChanges, type ChangeGroup } from '../sign-in-changes.ts';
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
  let sites = $state.raw<SiteLimit | undefined>();
  let profileMissing = $state(false);
  let changes = $state.raw<readonly ChangeGroup[] | undefined>();
  let changesMissing = $state(false);
  /** Whether the server has a provider of single sign-on. */
  let provider = $state(false);
  let unreachable = $state(false);
  let working = $state<Scope | undefined>();
  let endEditLinks = $state(false);
  let failure = $state<'unreachable' | 'refused' | undefined>();
  let open = true;
  /** A sign-out everywhere whose answer was lost: the server may have done it, and with `links` ended the edit links too. */
  let lost: { readonly links: boolean } | undefined;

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
      void readFeatures(session).then((features) => {
        provider = features?.provider !== undefined;
      });
      const [found, second, changed, limit] = await Promise.all([
        readProfile(session),
        readSecondFactor(session),
        readSignInChanges(session),
        readSiteLimit(session),
      ]);
      profile = found;
      profileMissing = found === undefined;
      factor = second;
      sites = limit;
      changes = changed;
      changesMissing = changed === undefined;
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

  /** A second factor follows a password; the passkeys of an account without one bring recovery codes too. */
  const hasFactor = $derived(profile?.has_password === true || (factor?.passkeys ?? 0) > 0);

  function factorText({ status, codesLeft, passkeys }: SecondFactor): string {
    if (passkeys > 0 && status !== 'active') {
      return t('account.factorPasskey', { count: codesLeft });
    }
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

  function moment(time: string): string {
    return i18n.date(new Date(time), { dateStyle: 'medium', timeStyle: 'short' });
  }

  function report(
    result: Exclude<SignOutResult, { kind: 'unreachable' | 'refused' }>,
    links: boolean,
  ): void {
    if (result.kind === 'replaced') {
      // The next page asks who is signed in, and says it.
      return;
    }
    if (result.kind === 'no-session') {
      const said = [t(lost === undefined ? 'account.noSession' : 'account.noSessionOpen')];
      if (lost?.links === true) {
        said.push(t('account.linksOpen'));
      } else if (links) {
        said.push(t('account.linksNotEnded'));
      }
      toast.warn(said.join(' '), { duration: 0 });
    } else if (result.ended === undefined) {
      toast.ok(t('account.signedOut'));
    } else {
      const said = [t('account.signedOutEverywhere', { count: result.ended })];
      if (links) {
        said.push(t('account.linksEnded', { count: result.editLinks ?? 0 }));
      }
      toast.ok(said.join(' '));
    }
  }

  async function signOut(scope: Scope): Promise<void> {
    failure = undefined;
    working = scope;
    const links = scope === 'everywhere' && endEditLinks;
    await keepingFocus(async () => {
      const result = await session.signOut(scope, links);
      if (result.kind !== 'unreachable' && result.kind !== 'refused') {
        // Said even when the visitor has left the page: they asked for it.
        report(result, links);
        if (open) {
          navigate(LOGIN_PATH, { replace: true });
        }
        return;
      }
      if (scope === 'everywhere' && result.kind === 'unreachable') {
        lost = { links: links || lost?.links === true };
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
        {#if sites !== undefined}
          <dt>{t('account.sites')}</dt>
          <dd>
            {t('account.sitesText', {
              used: i18n.number(sites.used),
              most: i18n.number(sites.most),
            })}
          </dd>
        {/if}
        {#if profile?.provider_only === true}
          <dt>{t('account.signIn')}</dt>
          <dd>{t('account.providerOnly')}</dd>
        {/if}
        {#if factor !== undefined && hasFactor}
          <dt>{t('account.factor')}</dt>
          <dd>{factorText(factor)}</dd>
        {/if}
        {#if factor !== undefined && factor.passkeys > 0}
          <dt>{t('account.passkeys')}</dt>
          <dd>{i18n.number(factor.passkeys)}</dd>
        {/if}
        {#if view.since !== undefined}
          <dt>{t('account.since')}</dt>
          <dd>{i18n.date(view.since, { dateStyle: 'medium', timeStyle: 'short' })}</dd>
        {/if}
      </dl>
      {#if profileMissing}
        <p class="hint">{t('account.profileMissing')}</p>
      {/if}
      {#if profile?.provider_only === true}
        <p class="hint">{t('account.providerOnlyWhat')}</p>
        {#if typeof profile.provider_access_until === 'string'}
          <p class="hint">
            {t('account.providerUntil', { date: moment(profile.provider_access_until) })}
          </p>
        {/if}
      {/if}
      {#if profile?.has_password === true}
        <p class="hint"><a href={PASSWORD_PATH}>{t('account.changePassword')}</a></p>
      {/if}
      {#if hasFactor}
        <p class="hint"><a href={SECOND_FACTOR_PATH}>{t('account.manageFactor')}</a></p>
      {/if}
      {#if profile?.provider_only !== true}
        <p class="hint"><a href={PASSKEYS_PATH}>{t('account.managePasskeys')}</a></p>
      {/if}
      {#if provider}
        <p class="hint"><a href={LINKS_PATH}>{t('account.manageProvider')}</a></p>
      {/if}
      <p class="hint"><a href={SESSIONS_PATH}>{t('account.sessions')}</a></p>
      <p class="hint"><a href={UPLOAD_PATH}>{t('account.upload')}</a></p>
      <p class="hint"><a href={TEXTS_PATH}>{t('account.texts')}</a></p>
      <p class="hint"><a href={USAGE_PATH}>{t('account.usage')}</a></p>
      <p class="hint"><a href={TOKENS_PATH}>{t('account.manageTokens')}</a></p>
      <p class="hint"><a href={DATA_PATH}>{t('account.manageData')}</a></p>
      {#if profile?.role === 'admin' || profile?.role === 'moderator'}
        <p class="hint"><a href={ADMIN_PATH}>{t('account.admin')}</a></p>
      {/if}
      <Checkbox
        label={t('account.linksToo')}
        hint={t('account.linksHint')}
        name="end-edit-links"
        disabled={working !== undefined}
        bind:checked={endEditLinks}
      />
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
      {#if changes !== undefined || changesMissing}
        <h2>{t('changes.title')}</h2>
        {#if changes === undefined}
          <p class="hint">{t('changes.missing')}</p>
        {:else if changes.length === 0}
          <p class="hint">{t('changes.none')}</p>
        {:else}
          <dl class="changes">
            {#each changes as change (change.text)}
              <dt>{t(change.text)}</dt>
              {#each change.times as time, n (n)}
                <dd>{i18n.date(time, { dateStyle: 'medium', timeStyle: 'short' })}</dd>
              {/each}
            {/each}
          </dl>
          <p class="hint">
            {t('changes.hint')}
            <!-- Here in any case: the menu above has the page only while there is a provider (#493). -->
            <a href={LINKS_PATH}>{t('account.manageProvider')}</a> ·
            <a href={TOKENS_PATH}>{t('account.manageTokens')}</a>
          </p>
          {#if changes.some(({ text }) => text.startsWith('changes.serviceToken'))}
            <p class="hint">{t('changes.serviceHint')}</p>
          {/if}
        {/if}
      {/if}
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

  h2 {
    margin: 0;
    font-size: var(--k-text-lg);
  }

  dd {
    grid-column: 2;
    margin: 0;
    overflow-wrap: anywhere;
  }

  /* The names of the changes are long: on a small screen no room is left beside them. */
  .changes {
    grid-template-columns: minmax(0, 1fr);
  }

  .changes dd {
    grid-column: 1;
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
