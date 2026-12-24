<script lang="ts" generics="Item">
  import { Button } from '@mozra-the-great/kern';
  import type { Snippet } from 'svelte';
  import { t } from '../../i18n/pages/tokens.ts';
  import type { Desk } from './desk.svelte.ts';
  import Step from './Step.svelte';

  /** The question before something that cannot be taken back. */
  interface Props {
    desk: Desk<Item>;
    title: string;
    what: string;
    action: string;
    /** Whether it takes something away; the button says so. */
    danger?: boolean;
    onconfirm: () => Promise<void>;
    oncancel: () => void;
    children?: Snippet;
  }

  let { desk, title, what, action, danger = true, onconfirm, oncancel, children }: Props = $props();
</script>

<Step {desk} {title}>
  <p>{what}</p>
  {@render children?.()}
  <div>
    <Button
      variant={danger ? 'danger' : 'primary'}
      loading={desk.working}
      loadingLabel={t('factor.working')}
      onclick={() => {
        desk.clear();
        void desk.run(onconfirm);
      }}
    >
      {action}
    </Button>
    <Button
      variant="secondary"
      disabled={desk.working}
      onclick={() => {
        desk.clear();
        oncancel();
      }}
    >
      {t('factor.cancel')}
    </Button>
  </div>
</Step>

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
