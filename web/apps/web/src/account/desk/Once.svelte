<script lang="ts" generics="Item">
  import { Button } from '@mozra-the-great/kern';
  import type { Snippet } from 'svelte';
  import CopyButton from '../../app/CopyButton.svelte';
  import { t } from '../../i18n/pages/tokens.ts';
  import type { Desk } from './desk.svelte.ts';
  import Step from './Step.svelte';

  /** A link or a secret, the one time it is shown. It is in the document only while this step is. */
  interface Props {
    desk: Desk<Item>;
    title: string;
    what: string;
    value: string;
    /** The name of the copy button. */
    copy: string;
    /** What the confirmation calls it: never the value itself. */
    name: string;
    /** Leaves this step. A page with a list calls `desk.renew()`: the list does not know the change yet. */
    ondone: () => void;
    children?: Snippet;
  }

  let { desk, title, what, value, copy, name, ondone, children }: Props = $props();
</script>

<Step {desk} {title}>
  <p>{t('once.what')} {what}</p>
  <code>{value}</code>
  <div>
    <CopyButton text={value} label={copy} value={name} />
  </div>
  {@render children?.()}
  <div>
    <Button
      onclick={() => {
        desk.clear();
        ondone();
      }}
    >
      {t('once.done')}
    </Button>
  </div>
</Step>

<style>
  code {
    max-width: var(--k-width-content);
    padding: var(--k-space-3);
    font-family: var(--k-font-mono);
    background: var(--k-bg-sunken);
  }
</style>
