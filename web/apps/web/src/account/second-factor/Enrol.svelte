<script lang="ts">
  import { Button, Input } from '@mozra-the-great/kern';
  import CopyButton from '../../app/CopyButton.svelte';
  import { t } from '../../i18n/pages/second-factor.ts';
  import { readCode } from '../code.ts';
  import { layerPath } from '../../tools/qr/render.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import type { Enrolment } from './second-factor.ts';
  import { grouped, qrScene } from './show.ts';

  /** The secret for the authenticator app, as a picture and as text, and the first code of the app. */
  interface Props {
    enrolment: Enrolment;
    /** The id of the heading of this step. */
    labelledby: string;
    /** Whether it is not known if the server took the last code. */
    uncertain: boolean;
    /** Sends the code; resolves to `true` when it was wrong. */
    onsubmit: (code: string) => Promise<boolean>;
    /** Asks the server what became of a code without an answer. */
    oncheck: () => void;
    oncancel: () => void;
  }

  let { enrolment, labelledby, uncertain, onsubmit, oncheck, oncancel }: Props = $props();

  let text = $state('');
  let error = $state<'login.totpForm' | 'factor.codeWrong' | undefined>();
  const scene = $derived(qrScene(enrolment.uri));

  async function send(): Promise<string | undefined> {
    const wrong = await onsubmit(String(readCode('totp', text)));
    // Whatever the answer was, the next try needs the code the app shows then.
    text = '';
    if (wrong) {
      error = 'factor.codeWrong';
      return 'code';
    }
    return undefined;
  }
</script>

<ol>
  <li>
    <p>{t('factor.scan')}</p>
    {#if scene !== undefined}
      <svg
        role="img"
        aria-label={t('factor.qr')}
        viewBox="0 0 {scene.side} {scene.side}"
        width="240"
        height="240"
        shape-rendering="crispEdges"
      >
        {#each scene.layers as layer (layer)}
          <path fill={layer.color} d={layerPath(layer)} />
        {/each}
      </svg>
    {/if}
    <p>{t('factor.typeIt', { issuer: enrolment.issuer })}</p>
    <p class="secret">
      <code>{grouped(enrolment.secret)}</code>
      <CopyButton
        text={enrolment.secret}
        label={t('factor.copySecret')}
        value={t('factor.theSecret')}
      />
    </p>
  </li>
  <li>
    <p>{t('factor.enterCode')}</p>
    <AccountForm
      {labelledby}
      submit={t('factor.turnOn')}
      working={t('factor.working')}
      check={() => {
        error = readCode('totp', text) === undefined ? 'login.totpForm' : undefined;
        return error === undefined ? undefined : 'code';
      }}
      {send}
    >
      <Input
        label={t('login.totp')}
        hint={t('login.totpHint')}
        name="code"
        autocomplete="one-time-code"
        inputmode="numeric"
        placeholder="000-000"
        error={error === undefined ? '' : t(error)}
        oninput={() => {
          error = undefined;
        }}
        bind:value={text}
      />
    </AccountForm>
  </li>
</ol>
<div class="actions">
  {#if uncertain}
    <Button variant="secondary" onclick={oncheck}>{t('factor.check')}</Button>
  {/if}
  <Button variant="ghost" onclick={oncancel}>{t('factor.cancel')}</Button>
</div>
<p class="note">{t('factor.cancelNote')}</p>

<style>
  ol {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-6);
    margin: 0;
    padding-left: var(--k-space-5);
  }

  p {
    margin: 0 0 var(--k-space-3);
    max-width: var(--k-prose-measure);
  }

  svg {
    display: block;
    max-width: 100%;
    height: auto;
    margin-bottom: var(--k-space-3);
  }

  .secret {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--k-space-3);
  }

  code {
    font-family: var(--k-font-mono);
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  .note {
    margin: 0;
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }
</style>
