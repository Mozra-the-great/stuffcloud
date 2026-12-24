<script lang="ts">
  import { Input, Textarea } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import type { Legal } from '../../legal/legal.ts';
  import { IMPRINT_PATH, PRIVACY_PATH } from '../../legal/paths.ts';
  import type { FieldErrors } from '../groups.ts';
  import {
    legal,
    LEGAL_LABELS,
    MAX_ADDITIONS,
    MAX_IMPRINT,
    missingFields,
    type LegalField,
  } from '../legal.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  /** What the operator says about themselves and adds to the privacy page. */
  let props: AdminPageProps = $props();

  /** What visitors do not find on the pages; nothing is said before the server has answered. */
  let missing = $state.raw<readonly LegalField[]>([]);
</script>

<p>{t('admin.legal.advice')}</p>
<p>
  <a href={IMPRINT_PATH}>{t('admin.legal.toImprint')}</a> ·
  <a href={PRIVACY_PATH}>{t('admin.legal.toPrivacy')}</a>
</p>
{#if missing.length > 0}
  <div class="missing">
    <h2>{t('admin.legal.missing')}</h2>
    <ul>
      {#each missing as field (field)}
        <li>{t(LEGAL_LABELS[field])}</li>
      {/each}
    </ul>
    <p>{t('admin.legal.missingHint')}</p>
  </div>
{/if}

<SettingsForm
  {...props}
  group={legal}
  resetWhat="admin.legal.reset"
  onversion={(value: Legal | undefined) => {
    missing = missingFields(value);
  }}
>
  {#snippet fields(draft: Legal, errors: FieldErrors, edited: (name: string) => void)}
    <Textarea
      keepHint
      label={t('admin.legal.imprint')}
      hint={t('admin.legal.imprintHint', { max: MAX_IMPRINT })}
      name="imprint"
      rows={6}
      error={errors['imprint']?.() ?? ''}
      oninput={() => {
        edited('imprint');
      }}
      bind:value={draft.imprint}
    />
    <Input
      keepHint
      label={t('admin.legal.abuse')}
      hint={t('admin.legal.abuseHint')}
      name="abuse_email"
      type="email"
      autocomplete="off"
      error={errors['abuse_email']?.() ?? ''}
      oninput={() => {
        edited('abuse_email');
      }}
      bind:value={draft.abuse_email}
    />
    <Textarea
      keepHint
      label={t('admin.legal.additionsEn')}
      hint={t('admin.legal.additionsHint', { max: MAX_ADDITIONS })}
      name="privacy_additions_en"
      rows={8}
      error={errors['privacy_additions_en']?.() ?? ''}
      oninput={() => {
        edited('privacy_additions_en');
      }}
      bind:value={draft.privacy_additions_en}
    />
    <Textarea
      keepHint
      label={t('admin.legal.additionsDe')}
      hint={t('admin.legal.additionsHint', { max: MAX_ADDITIONS })}
      name="privacy_additions_de"
      rows={8}
      error={errors['privacy_additions_de']?.() ?? ''}
      oninput={() => {
        edited('privacy_additions_de');
      }}
      bind:value={draft.privacy_additions_de}
    />
  {/snippet}
</SettingsForm>

<style>
  p,
  ul {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }

  .missing {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    padding: var(--k-space-4);
    border: 1px solid var(--k-line);
  }

  h2 {
    margin: 0;
    font-size: var(--k-text-lg);
  }
</style>
