<script lang="ts">
  import { Button, Mascot, StatusMessage } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import { t } from '../../i18n/pages/legal.ts';
  import { mailto, readLegal, type Legal } from '../../legal/legal.ts';
  import { PRIVACY_PATH } from '../../legal/paths.ts';
  import { MASCOT_URLS } from '../mascots.ts';
  import './page.css';
  import './legal.css';

  /** Who runs this server and where to report misuse (A-12, ADR 0044): the operator's own words, as plain text. */
  let legal = $state.raw<Legal | undefined>();
  let asked = $state(false);
  let asking = $state(false);
  let heading: HTMLElement | undefined = $state();

  async function ask(): Promise<void> {
    asking = true;
    legal = await readLegal(window.location.origin);
    asking = false;
    asked = true;
  }

  async function askAgain(): Promise<void> {
    await ask();
    if (legal !== undefined) {
      // The button is gone: go on at the top, above what has appeared.
      heading?.focus();
    }
  }

  onMount(() => {
    void ask();
  });
</script>

<section class="page legal">
  <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
  <h1 class="page-title" tabindex="-1" bind:this={heading}>{t('imprint.title')}</h1>
  <StatusMessage
    kind="alert"
    message={asked && legal === undefined ? t('imprint.unanswered') : ''}
  />
  {#if legal !== undefined}
    {#if legal.imprint !== ''}
      <h2>{t('imprint.who')}</h2>
      <p class="own">{legal.imprint}</p>
    {/if}
    {#if legal.abuse_email !== ''}
      <h2>{t('imprint.abuse')}</h2>
      <p>{t('imprint.abuseText')}</p>
      <p><a href={mailto(legal.abuse_email)}>{legal.abuse_email}</a></p>
    {/if}
    {#if legal.imprint === '' && legal.abuse_email === ''}
      <p>{t('imprint.none')}</p>
    {/if}
  {:else if asked}
    <div>
      <Button
        variant="secondary"
        loading={asking}
        loadingLabel={t('legal.loading')}
        onclick={() => void askAgain()}
      >
        {t('legal.retry')}
      </Button>
    </div>
  {:else}
    <p>{t('legal.loading')}</p>
  {/if}
  <p><a href={PRIVACY_PATH}>{t('privacy.title')}</a></p>
</section>
