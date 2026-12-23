<script lang="ts">
  import { Input, RadioGroup, Select } from '@mozra-the-great/kern';
  import AccountForm from '../account/pages/AccountForm.svelte';
  import { i18n } from '../i18n/index.ts';
  import { t } from '../i18n/pages/admin.ts';
  import type { FieldErrors } from './groups.ts';
  import { AREA_TEXTS, checkForm, type TokenFields } from './token-form.ts';
  import { AREAS, type ApiToken } from './tokens.ts';

  /** A new token: its name, how long it lives, and what it may do. Or a token that is there (`token`), to change it. */
  interface Props {
    labelledby: string;
    fields: TokenFields;
    errors: FieldErrors;
    token?: ApiToken;
    send: () => Promise<string | undefined>;
  }

  let { labelledby, fields = $bindable(), errors = $bindable(), token, send }: Props = $props();

  const edited = (name: string): void => {
    errors = { ...errors, [name]: undefined };
  };
</script>

<AccountForm
  {labelledby}
  submit={t(token === undefined ? 'admin.token.create' : 'admin.people.continue')}
  working={t('factor.working')}
  check={() => {
    errors = checkForm(fields, token);
    return Object.keys(errors)[0];
  }}
  {send}
>
  {#if token === undefined}
    <Input
      keepHint
      label={t('admin.token.name')}
      hint={t('admin.token.nameHint')}
      name="name"
      autocomplete="off"
      autocapitalize="none"
      spellcheck="false"
      error={errors['name']?.() ?? ''}
      oninput={() => {
        edited('name');
      }}
      bind:value={fields.name}
    />
  {:else}
    <RadioGroup
      label={t('admin.token.expiry')}
      name="expiry"
      options={[
        {
          value: 'keep',
          label: t('admin.token.keepExpiry'),
          hint:
            token.expires === undefined
              ? t('admin.token.never')
              : i18n.date(token.expires, { dateStyle: 'medium', timeStyle: 'short' }),
        },
        { value: 'new', label: t('admin.token.newExpiry') },
      ]}
      error={fields.expiry === 'keep' ? (errors['expires_at']?.() ?? '') : ''}
      onchange={() => {
        errors = { ...errors, expires_at: undefined, [AREAS[0]]: undefined };
      }}
      bind:value={fields.expiry}
    />
  {/if}
  {#if fields.expiry === 'new'}
    <Input
      keepHint
      label={t('admin.token.days')}
      hint={t('admin.token.daysHint')}
      name="expires_at"
      inputmode="numeric"
      autocomplete="off"
      error={errors['expires_at']?.() ?? ''}
      oninput={() => {
        edited('expires_at');
      }}
      bind:value={fields.days}
    />
  {/if}
  <fieldset>
    <legend>{t('admin.token.scopes')}</legend>
    <p>{t('admin.token.scopesHint')}</p>
    {#each AREAS as area (area)}
      <Select
        label={t(AREA_TEXTS[area])}
        name={area}
        error={errors[area]?.() ?? ''}
        onchange={() => {
          // The first field stands for "nothing chosen", whichever is chosen then.
          errors = { ...errors, [area]: undefined, [AREAS[0]]: undefined };
        }}
        options={[
          { value: '', label: t('admin.token.noAccess') },
          { value: 'read', label: t('admin.token.read') },
          { value: 'write', label: t('admin.token.write') },
        ]}
        bind:value={fields.levels[area]}
      />
    {/each}
    {#if fields.unknown.length > 0}
      <p>{t('admin.token.unknownScopes', { scopes: fields.unknown.join(', ') })}</p>
    {/if}
  </fieldset>
</AccountForm>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  legend {
    padding: 0;
    font-weight: 500;
  }

  p {
    margin: 0;
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }
</style>
