<script lang="ts">
  import { Button, Navbar, type NavbarItem, type ThemeToggle } from '@mozra-the-great/kern';
  import type { Component, ComponentProps } from 'svelte';
  import { ACCOUNT_PATH, isAccountArea } from '../account/paths.ts';
  import { t } from '../i18n/index.ts';
  import logoUrl from '@mozra-the-great/kern/assets/code/logo/logo.svg?url';
  import { APP_NAME } from './brand.ts';
  import LanguageSwitch from './LanguageSwitch.svelte';
  import { TOOLS_PATH } from './routes.ts';

  interface Props {
    /** Normalised path of the page on screen, for `aria-current`. */
    currentPath: string;
    /** What the search button shows as its shortcut hint. */
    shortcut: string;
    onsearch: () => void;
    /** kern's `ThemeToggle` once the season layer has loaded (SPEC 12); absent before. */
    seasonToggle?: SeasonToggle | undefined;
  }

  type SeasonToggle = Component<ComponentProps<typeof ThemeToggle>>;

  let { currentPath, shortcut, onsearch, seasonToggle }: Props = $props();

  const toolsCurrent = $derived(
    currentPath === TOOLS_PATH || currentPath.startsWith(`${TOOLS_PATH}/`),
  );
  const items = $derived<NavbarItem[]>([
    { label: t('nav.tools'), href: TOOLS_PATH, current: toolsCurrent },
    // The same for everybody: who is signed in is asked on the account pages only (ADR 0028).
    { label: t('nav.account'), href: ACCOUNT_PATH, current: isAccountArea(currentPath) },
  ]);
</script>

<!--
  kern's Navbar (ADR 0014): the links and, on a phone, the actions too (search and language) live in the
  menu panel it opens (`actionsInMenu`, kern 0.16.0); a navigation or a click on a link closes it, so does
  the search button (`close`), and Escape returns the focus to the menu button.
-->
<Navbar {items} actionsInMenu label={t('nav.main')} menuLabel={t('nav.menu')}>
  {#snippet brand()}
    <a class="brand" href="/">
      <img src={logoUrl} alt="" width="42" height="21" />
      <span>{APP_NAME}</span>
    </a>
  {/snippet}
  {#snippet actions({ close })}
    <Button
      variant="secondary"
      size="sm"
      aria-keyshortcuts="Control+K Meta+K"
      onclick={() => {
        close();
        onsearch();
      }}
    >
      {t('search.open')}
      <kbd>{shortcut}</kbd>
    </Button>
    <LanguageSwitch />
    {#if seasonToggle}
      {@const SeasonButton = seasonToggle}
      <!--
        Dark only (SPEC 12): `themeControl={false}` leaves out kern's light/dark switch and never touches the
        page theme, so only the season button remains while a set is active (the set's icon and name; its
        card holds the facts and the switch that hides the decoration for this visitor). `size="sm"` matches
        the search and language buttons next to it (kern 0.17.0).
      -->
      <SeasonButton themeControl={false} size="sm" />
    {/if}
  {/snippet}
</Navbar>

<style>
  .brand {
    display: inline-flex;
    align-items: center;
    gap: var(--k-space-3);
  }

  .brand span {
    font-size: 18px;
  }

  /* At 320 px the name has to leave room for the menu button on the same row (kern's brand does not shrink). */
  @media (max-width: 400px) {
    .brand {
      gap: var(--k-space-2);
    }

    .brand span {
      font-size: 16px;
    }
  }

  kbd {
    font: 12px var(--k-font-mono);
    color: var(--k-fg-muted);
  }
</style>
