<script lang="ts">
  import { Input, RadioGroup, Select } from '@mozra-the-great/kern';
  import type { components } from '@stuffcloud/api-client';
  import AccountForm from '../pages/AccountForm.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/tokens.ts';
  import type { FieldErrors } from '../desk/lists.ts';
  import { AREA_HINTS, AREA_TEXTS, areasOf, checkForm, type TokenFields } from './token-form.ts';
  import { AREAS, type ApiToken } from './tokens.ts';

  type Role = components['schemas']['Role'];

  /** A new token: its name, how long it lives, and what it may do. Or a token that is there (`token`), to change it. */
  interface Props {
    labelledby: string;
    fields: TokenFields;
    errors: FieldErrors;
    token?: ApiToken;
    /** The role of the account, where it is known: what that does not allow is not offered. */
    role?: Role | undefined;
    send: () => Promise<string | undefined>;
  }

  let {
    labelledby,
    fields = $bindable(),
    errors = $bindable(),
    token,
    role,
    send,
  }: Props = $props();

  const edited = (name: string): void => {
    errors = { ...errors, [name]: undefined };
  };
</script>

<AccountForm
  {labelledby}
  submit={t(token === undefined ? 'token.create' : 'token.continue')}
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
      label={t('token.name')}
      hint={t('token.nameHint')}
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
      label={t('token.expiry')}
      name="expiry"
      options={[
        {
          value: 'keep',
          label: t('token.keepExpiry'),
          hint:
            token.expires === undefined
              ? t('token.never')
              : i18n.date(token.expires, { dateStyle: 'medium', timeStyle: 'short' }),
        },
        { value: 'new', label: t('token.newExpiry') },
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
      label={t('token.days')}
      hint={t('token.daysHint')}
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
    <legend>{t('token.scopes')}</legend>
    <p>{t('token.scopesHint')}</p>
    {#each areasOf(role, token) as area (area)}
      {@const hint = AREA_HINTS[area]}
      <Select
        keepHint
        label={t(AREA_TEXTS[area])}
        hint={hint === undefined ? '' : t(hint)}
        name={area}
        error={errors[area]?.() ?? ''}
        onchange={() => {
          // The first field stands for "nothing chosen", whichever is chosen then.
          errors = { ...errors, [area]: undefined, [AREAS[0]]: undefined };
        }}
        options={[
          { value: '', label: t('token.noAccess') },
          { value: 'read', label: t('token.read') },
          { value: 'write', label: t('token.write') },
        ]}
        bind:value={fields.levels[area]}
      />
    {/each}
    {#if fields.unknown.length > 0}
      <p>{t('token.unknownScopes', { scopes: fields.unknown.join(', ') })}</p>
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
