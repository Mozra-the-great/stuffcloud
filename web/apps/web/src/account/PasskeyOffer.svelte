<script lang="ts">
  import { Button } from '@mozra-the-great/kern';
  import { t } from '../i18n/pages/account.ts';
  import { passkeyText, type Place } from './passkey-text.ts';

  /** The way without a password, next to a form that asks for one; or why this browser does not have it. */
  interface Props {
    /** What keeps this browser from using a passkey. */
    obstacle: 'insecure' | 'unsupported' | undefined;
    place: Place;
    /** Leads over from the form. */
    or: string;
    label: string;
    waiting: boolean;
    onclick: () => void;
  }

  let { obstacle, place, or, label, waiting, onclick }: Props = $props();
</script>

{#if obstacle === undefined}
  <div>
    <p>{or}</p>
    <Button
      variant="secondary"
      loading={waiting}
      loadingLabel={t('passkey.waiting')}
      onclick={() => {
        onclick();
      }}
    >
      {label}
    </Button>
  </div>
{:else}
  <p>{passkeyText({ kind: 'prompt', problem: obstacle }, place)}</p>
{/if}

<style>
  div {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--k-space-3);
  }

  p {
    margin: 0;
    max-width: var(--k-prose-measure);
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }
</style>
