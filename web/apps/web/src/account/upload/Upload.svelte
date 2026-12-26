<script lang="ts">
  import { Select } from '@mozra-the-great/kern';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import { t } from '../../i18n/pages/upload.ts';
  import { Desk } from '../desk/desk.svelte.ts';
  import DeskFrame from '../desk/DeskFrame.svelte';
  import type { ListResult } from '../desk/lists.ts';
  import { failureText } from '../failure.ts';
  import { ACCOUNT_PATH, loginPath, UPLOAD_PATH } from '../paths.ts';
  import { sharedSession, type SessionStore } from '../session.ts';
  import { readHosting, readTargets, type Hosting, type Target } from './site.ts';
  import SiteUpload from './SiteUpload.svelte';

  /** A folder or an archive as the new version of an own site (#52). Making a site is not part of it (#58). */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  const navigate = getNavigate();
  let hosting = $state.raw<Hosting | undefined>();
  let forbidden = $state(false);
  let chosen = $state('');
  let busy = $state(false);

  async function read(): Promise<ListResult<Target>> {
    const view = await session.read();
    if (view === undefined) {
      return { kind: 'unreachable' };
    }
    if (view.kind !== 'signed-in') {
      return { kind: 'signed-out' };
    }
    const [options, targets] = await Promise.all([readHosting(session), readTargets(session)]);
    if (targets.kind === 'read') {
      if (options === undefined) {
        return { kind: 'unreachable' };
      }
      hosting = options;
      chosen = targets.items[0]?.address ?? '';
    }
    return targets;
  }

  const signedOut = (): void => {
    navigate(loginPath(UPLOAD_PATH), { replace: true });
  };
  const desk = new Desk<Target>(read, () => ({
    onsignedout: signedOut,
    onforbidden: () => {
      forbidden = true;
    },
  }));
</script>

<section class="page">
  <h1 class="page-title">{t('upload.title')}</h1>
  {#if forbidden}
    <p role="alert">{failureText({ kind: 'refused' })}</p>
  {:else}
    <p class="intro">{t('upload.intro')}</p>
    <DeskFrame {desk}>
      {#snippet children(targets: readonly Target[])}
        {@const target = targets.find(({ address }) => address === chosen)}
        {#if hosting?.enabled !== true}
          <p>{t('upload.hostingOff')}</p>
        {:else if target === undefined}
          <p>{t('upload.noSites')}</p>
        {:else}
          {#if targets.length > 1}
            <Select
              label={t('upload.site')}
              options={targets.map(({ address }) => ({ value: address, label: address }))}
              disabled={busy}
              bind:value={chosen}
            />
          {/if}
          {#key target.address}
            <SiteUpload
              {session}
              {target}
              most={hosting.most}
              ratio={hosting.ratio}
              bind:busy
              onsignedout={signedOut}
            />
          {/key}
        {/if}
      {/snippet}
    </DeskFrame>
  {/if}
  <p class="hint"><a href={ACCOUNT_PATH}>{t('upload.back')}</a></p>
</section>

<style>
  .intro {
    margin: 0;
    max-width: var(--k-prose-measure);
  }
</style>
