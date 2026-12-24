<script lang="ts">
  import { LiveAnnouncer, OnlineStatus, SkipLink, Toaster } from '@mozra-the-great/kern';
  import { PROVIDER_PATH } from '../account/paths.ts';
  import { endTrip } from '../account/provider/trip-mark.ts';
  import { i18n, t } from '../i18n/index.ts';
  import { provideNavigate, provideTools } from './context.ts';
  import Footer from './Footer.svelte';
  import Header from './Header.svelte';
  import Outlet from './Outlet.svelte';
  import type { Router } from './router/router.svelte.ts';
  import type { SeasonLayer } from './season.ts';
  import SearchDialog from './SearchDialog.svelte';
  import { isSearchShortcut, searchShortcutLabel } from './shortcut.ts';
  import type { ShownTools } from './shown-tools.svelte.ts';

  interface Props {
    router: Router;
    tools: ShownTools;
    /**
     * Loads the season layer (SPEC 12): the app passes `loadSeasonLayer`; without it (tests of the
     * shell) the page has no season decoration.
     */
    season?: (() => Promise<SeasonLayer>) | undefined;
  }

  let { router, tools, season }: Props = $props();

  // The season layer, once loaded and started with the admin's choice; it never delays the page.
  let layer = $state<SeasonLayer | undefined>();
  $effect(() => {
    if (season === undefined) {
      return;
    }
    let live = true;
    void season()
      .then(async (loaded) => {
        await loaded.startSeason(window.location.origin);
        if (live) {
          layer = loaded;
        }
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  });
  // The season button speaks the app's language.
  $effect(() => {
    layer?.applyLanguage(i18n.locale);
  });

  provideTools(() => tools);
  provideNavigate(() => router);

  // Set after mount by kern's `OnlineStatus` (`bind:online`); the page is assumed online until then.
  let online = $state(true);
  const shortcut = searchShortcutLabel(navigator.userAgent);
  let searchOpen = $state(false);

  // The router's listeners live as long as the shell: link clicks, back/forward.
  $effect(() => router.start());

  // Whoever sees a page of the app again has given up the way to the sign-in provider (#493). Only the page the
  // provider sends people back to takes what was kept for it.
  function giveUpTrip(): void {
    if (router.current.path !== PROVIDER_PATH) {
      endTrip();
    }
  }
  $effect(giveUpTrip);

  function onKeydown(event: KeyboardEvent): void {
    if (isSearchShortcut(event)) {
      event.preventDefault();
      searchOpen = true;
    }
  }
</script>

<!-- `persisted`: back out of the back/forward cache, where no code of the page runs again. -->
<svelte:window
  onkeydown={onKeydown}
  onpageshow={(event: PageTransitionEvent) => {
    if (event.persisted) {
      giveUpTrip();
    }
  }}
/>

<SkipLink target="main" label={t('skip.toContent')} />
<!-- Before OnlineStatus: that component announces through the first live region that is mounted. -->
<LiveAnnouncer />
{#if layer}
  <!-- Particles and corner sprite of the active set, fixed behind the content (kern's SeasonDecor). -->
  <layer.SeasonDecor />
{/if}
<div class="frame">
  <Header
    currentPath={router.current.path}
    {shortcut}
    seasonToggle={layer?.ThemeToggle}
    onsearch={() => {
      searchOpen = true;
    }}
  />
  {#if layer}<layer.SeasonDecor edge="top" />{/if}
  <OnlineStatus
    bind:online
    offlineTitle={t('offline.title')}
    offlineText={t('offline.hint')}
    onlineText={t('offline.back')}
  />
  <Outlet {router} offline={!online} />
  {#if layer}<layer.SeasonDecor edge="bottom" />{/if}
  <Footer />
</div>
<SearchDialog
  bind:open={searchOpen}
  tools={tools.list}
  onnavigate={(href: string) => {
    router.navigate(href);
  }}
/>
<Toaster position="bottom-left" label={t('toast.region')} dismissLabel={t('toast.dismiss')} />

<style>
  .frame {
    display: flex;
    flex-direction: column;
    max-width: var(--k-width-page);
    min-height: 100vh;
    margin: 0 auto;
    border-left: 1px solid var(--k-line);
    border-right: 1px solid var(--k-line);
  }
</style>
