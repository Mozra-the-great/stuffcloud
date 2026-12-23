<script lang="ts">
  import { Button } from '@mozra-the-great/kern';
  import CopyButton from '../../app/CopyButton.svelte';
  import DownloadButton from '../../app/DownloadButton.svelte';
  import { t } from '../../i18n/pages/second-factor.ts';
  import { codesFile } from './show.ts';

  /** The recovery codes, the one time they are shown. */
  interface Props {
    codes: readonly string[];
    login: string;
    ondone: () => void;
  }

  let { codes, login, ondone }: Props = $props();
</script>

<p>{t('factor.codesOnce')}</p>
<ol>
  {#each codes as code (code)}
    <li><code>{code}</code></li>
  {/each}
</ol>
<div>
  <CopyButton text={codes.join('\n')} label={t('factor.copyCodes')} value={t('factor.theCodes')} />
  <DownloadButton
    label={t('factor.downloadCodes')}
    name="stuffcloud-recovery-codes.txt"
    type="text/plain"
    getContent={() =>
      codesFile(t('factor.fileTitle', { login, host: window.location.host }), codes)}
  />
</div>
<div>
  <Button onclick={ondone}>{t('factor.codesSaved')}</Button>
</div>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  ol {
    display: grid;
    grid-template-columns: repeat(
      auto-fit,
      minmax(min(100%, calc(var(--k-width-content) / 3)), 1fr)
    );
    gap: var(--k-space-2) var(--k-space-6);
    margin: 0;
    padding-left: var(--k-space-6);
    max-width: var(--k-width-content);
  }

  code {
    font-family: var(--k-font-mono);
  }

  div {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
