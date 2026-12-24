<script lang="ts">
  import { t } from '../../i18n/pages/zones.ts';
  import type { Zone } from '../zones.ts';

  /** The names that follow from the address of this server and from other zones: nobody can take them here. */
  interface Props {
    zone: Zone;
  }

  let { zone }: Props = $props();
</script>

{#if zone.derived.length > 0}
  <div>
    <p>{t('zones.derived')}</p>
    <ul>
      {#each zone.derived as { name, from, address } (address)}
        <li>{t(from === 'app' ? 'zones.derivedApp' : 'zones.derivedZone', { name, address })}</li>
      {/each}
    </ul>
  </div>
{/if}

<style>
  div {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    max-width: var(--k-prose-measure);
  }

  p,
  ul {
    margin: 0;
  }

  ul {
    padding-inline-start: var(--k-space-5);
  }
</style>
