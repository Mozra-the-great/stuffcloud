<script lang="ts">
  import { Button } from '@mozra-the-great/kern';

  /** The way through the provider of single sign-on, next to a form that asks for a password. */
  interface Props {
    /** Leads over from the form. */
    or: string;
    /** What the operator has named the sign-in. */
    label: string;
    waiting: boolean;
    waitingLabel: string;
    onclick: () => void;
  }

  let { or, label, waiting, waitingLabel, onclick }: Props = $props();
</script>

<div>
  <p>{or}</p>
  <Button
    variant="secondary"
    loading={waiting}
    loadingLabel={waitingLabel}
    onclick={() => {
      onclick();
    }}
  >
    {label}
  </Button>
</div>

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
