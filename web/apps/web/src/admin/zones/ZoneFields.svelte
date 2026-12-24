<script lang="ts">
  import { Checkbox, Input, RadioGroup, Switch, Textarea } from '@mozra-the-great/kern';
  import type { FieldErrors } from '../../account/desk/lists.ts';
  import { t } from '../../i18n/pages/zones.ts';
  import { ROLE_TEXTS, ROLES } from '../resources.ts';
  import type { ZoneDraft } from '../zones.ts';

  /** Every setting of a zone (SPEC 5.2). */
  interface Props {
    draft: ZoneDraft;
    errors: FieldErrors;
    /** Called with the name of a field that changed. */
    edited: (name: string) => void;
  }

  let { draft = $bindable(), errors, edited }: Props = $props();

  const errorOf = (name: string): string => errors[name]?.() ?? '';
</script>

<Input
  keepHint
  label={t('zones.subLevel')}
  hint={t('zones.subLevelHint')}
  name="sub_level"
  autocomplete="off"
  autocapitalize="none"
  spellcheck="false"
  error={errorOf('sub_level')}
  oninput={() => {
    edited('sub_level');
  }}
  bind:value={draft.sub_level}
/>
<Switch
  label={t('zones.enabled')}
  hint={t('zones.enabledHint')}
  name="enabled"
  bind:checked={draft.enabled}
/>
<RadioGroup
  label={t('zones.who')}
  name="who"
  options={[
    { value: 'roles', label: t('zones.byRole') },
    { value: 'accounts', label: t('zones.byList'), hint: t('zones.byListHint') },
  ]}
  bind:value={draft.who}
/>
{#if draft.who === 'accounts'}
  <Textarea
    keepHint
    label={t('zones.accounts')}
    hint={t('zones.accountsHint')}
    name="hosting_accounts"
    rows={4}
    spellcheck={false}
    autocapitalize="off"
    error={errorOf('hosting_accounts')}
    oninput={() => {
      edited('hosting_accounts');
    }}
    bind:value={draft.hosting_accounts}
  />
{:else}
  <fieldset>
    <legend>{t('zones.roles')}</legend>
    {#each ROLES as role (role)}
      <Checkbox
        label={t(ROLE_TEXTS[role])}
        name="hosting_roles"
        value={role}
        bind:checked={draft.roles[role]}
      />
    {/each}
  </fieldset>
{/if}
<Switch
  label={t('zones.anonymous')}
  hint={t('zones.anonymousHint')}
  name="anonymous_hosting"
  bind:checked={draft.anonymous_hosting}
/>
<Switch
  label={t('zones.public')}
  hint={t('zones.publicHint')}
  name="public_sites"
  bind:checked={draft.public_sites}
/>
<Switch
  label={t('zones.interstitial')}
  hint={t('zones.interstitialHint')}
  name="interstitial"
  bind:checked={draft.interstitial}
/>
<Textarea
  keepHint
  label={t('zones.reserved')}
  hint={t('zones.reservedHint')}
  name="reserved_names"
  rows={4}
  spellcheck={false}
  autocapitalize="off"
  error={errorOf('reserved_names')}
  oninput={() => {
    edited('reserved_names');
  }}
  bind:value={draft.reserved_names}
/>
<Input
  keepHint
  label={t('zones.dns')}
  hint={t('zones.dnsHint')}
  name="dns_provider"
  autocomplete="off"
  autocapitalize="none"
  spellcheck="false"
  error={errorOf('dns_provider')}
  oninput={() => {
    edited('dns_provider');
  }}
  bind:value={draft.dns_provider}
/>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  legend {
    margin-bottom: var(--k-space-2);
    padding: 0;
    font-weight: 500;
  }
</style>
