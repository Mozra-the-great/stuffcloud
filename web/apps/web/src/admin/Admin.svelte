<script lang="ts">
  import { Mascot } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import '../app/pages/page.css';
  import { readProfile } from '../account/offers.ts';
  import { ACCOUNT_PATH, ADMIN_PATH, loginPath } from '../account/paths.ts';
  import { sharedSession, type SessionStore } from '../account/session.ts';
  import { getNavigate } from '../app/context.ts';
  import ErrorState from '../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../app/mascots.ts';
  import type { RouteParams } from '../app/router/match.ts';
  import { t } from '../i18n/pages/admin.ts';
  import {
    ADMIN_PAGES,
    adminPath,
    pagesFor,
    type AdminPage,
    type AdminPageProps,
  } from './pages.ts';
  import type { Component } from 'svelte';

  /**
   * The frame of the admin area: finds out who is there and loads the page of the address. It shows the area
   * only to an admin, and to a moderator the pages for that role, so that nobody meets forms that cannot work; the server decides about every request.
   */
  interface Props {
    params?: RouteParams;
    session?: SessionStore;
  }

  let { params = {}, session = sharedSession() }: Props = $props();

  type State = 'checking' | 'silent' | 'forbidden' | 'ready';

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-heading`;
  // The router mounts the frame anew for every address.
  // svelte-ignore state_referenced_locally
  const wanted = params['page'];
  const page = ADMIN_PAGES.find(({ id }) => id === wanted);
  const path = page === undefined ? ADMIN_PATH : adminPath(page);
  const known = page !== undefined || wanted === undefined;

  let status = $state<State>(known ? 'checking' : 'ready');
  let login = $state('');
  let pages = $state.raw<readonly AdminPage[]>([]);
  let Content = $state.raw<Component<AdminPageProps> | undefined>();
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
      navigate(loginPath(path), { replace: true });
      return;
    }
    const profile = await readProfile(session);
    if (closed()) {
      return;
    }
    if (profile === undefined) {
      status = 'silent';
      return;
    }
    pages = pagesFor(profile.role);
    if (page === undefined ? pages.length === 0 : !pages.includes(page)) {
      status = 'forbidden';
      return;
    }
    login = view.login;
    try {
      Content = (await page?.load())?.default;
      status = 'ready';
    } catch {
      status = 'silent';
    }
  }

  onMount(() => {
    if (known) {
      void check();
    }
    return (): void => {
      open = false;
    };
  });
</script>

{#if status === 'silent'}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={status === 'checking'}>
    {#if page === undefined}
      <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
    {/if}
    <h1 class="page-title" id={headingId}>
      {known ? t(page?.title ?? 'admin.title') : t('admin.unknown')}
    </h1>
    {#if status === 'checking'}
      <p>{t('admin.checking')}</p>
    {:else if status === 'forbidden'}
      <p>{t('admin.forbidden')}</p>
      <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
    {:else if page !== undefined && Content !== undefined}
      <p>{t(page.about)}</p>
      <Content
        {session}
        {login}
        {headingId}
        onsignedout={() => void check()}
        onforbidden={() => {
          status = 'forbidden';
        }}
      />
      <p><a href={ADMIN_PATH}>{t('admin.back')}</a></p>
    {:else if !known}
      <p><a href={ADMIN_PATH}>{t('admin.back')}</a></p>
    {:else}
      <ul>
        {#each pages as entry (entry.id)}
          <li>
            <a href={adminPath(entry)}>{t(entry.title)}</a>
            <span>{t(entry.about)}</span>
          </li>
        {/each}
      </ul>
      <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
    {/if}
  </section>
{/if}

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-1);
    max-width: var(--k-prose-measure);
  }

  span {
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
