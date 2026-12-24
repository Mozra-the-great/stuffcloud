<script lang="ts">
  import { onMount } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { t } from '../../i18n/pages/tokens.ts';
  import { failureText } from '../failure.ts';
  import { readProfile, type Profile } from '../offers.ts';
  import { ACCOUNT_PATH, loginPath, TOKENS_PATH } from '../paths.ts';
  import { sharedSession, type SessionStore } from '../session.ts';
  import TokenDesk from './TokenDesk.svelte';
  import { ownTokens } from './tokens.ts';

  /** The person's own API tokens (#418): seeing, making, changing and revoking them. */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  const navigate = getNavigate();
  let status = $state<'checking' | 'silent' | 'refused' | 'ready'>('checking');
  let profile = $state.raw<Profile | undefined>();
  let open = true;
  /** Asked again after every answer: the visitor may have left meanwhile. */
  const closed = (): boolean => !open;

  async function check(): Promise<void> {
    status = 'checking';
    const view = await session.read();
    if (closed()) {
      return;
    }
    if (view === undefined) {
      status = 'silent';
      return;
    }
    if (view.kind !== 'signed-in') {
      navigate(loginPath(TOKENS_PATH), { replace: true });
      return;
    }
    // The role says which rights a token can have.
    const found = await readProfile(session);
    if (closed()) {
      return;
    }
    profile = found;
    status = found === undefined ? 'silent' : 'ready';
  }

  onMount(() => {
    void check();
    return (): void => {
      open = false;
    };
  });
</script>

{#if status === 'silent'}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={status === 'checking'}>
    <h1 class="page-title">{t('token.title')}</h1>
    {#if status === 'ready' && profile !== undefined}
      <p>{t('token.about')}</p>
      <TokenDesk
        {session}
        api={ownTokens}
        login={profile.login}
        owner={profile.login}
        role={profile.role}
        onsignedout={() => void check()}
        onforbidden={() => {
          status = 'refused';
        }}
      />
    {:else}
      <p role={status === 'refused' ? 'alert' : undefined}>
        {status === 'refused' ? failureText({ kind: 'refused' }) : t('token.checking')}
      </p>
    {/if}
    <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
  </section>
{/if}

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
