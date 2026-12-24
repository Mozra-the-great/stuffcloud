<script lang="ts">
  import { Input, RadioGroup, StatusMessage, Textarea } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import { PROVIDER_PATH } from '../../account/paths.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import type { FieldErrors } from '../groups.ts';
  import {
    mapsNoAdmin,
    oidc,
    provisioningText,
    PROVISIONINGS,
    ROLE_TEXTS,
    ROLES,
    type OidcDraft,
  } from '../oidc.ts';
  import type { AdminPageProps } from '../pages.ts';
  import { SECRET_PREFIX } from '../secret-field.ts';
  import { readSecrets, reasonText, type SecretsStatus } from '../secrets.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();

  const callback = `${window.location.origin}${PROVIDER_PATH}`;

  /** Whether a secret can be stored. Without an answer it is offered: the server decides. */
  let secrets = $state.raw<SecretsStatus | undefined>();
  const storable = $derived(secrets?.writable !== false);

  onMount(async () => {
    const found = await readSecrets(props.session);
    secrets = found.kind === 'read' ? found.status : undefined;
  });

  /** Who gets a new secret, typed in or from a variable: somebody else may have changed the issuer (#383). */
  function receiver(draft: OidcDraft): string {
    const { issuer } = oidc.toValue(draft);
    return issuer === '' ? '' : t('admin.sso.valueHint', { issuer });
  }

  function secretOptions({
    secret,
  }: OidcDraft): { value: string; label: string; hint?: string; disabled?: boolean }[] {
    return [
      ...(secret === undefined
        ? []
        : [
            {
              value: 'stored',
              label: t('admin.sso.keep'),
              hint:
                secret.setAt === undefined
                  ? t('admin.smtp.keepHint')
                  : t('admin.smtp.setAt', {
                      date: i18n.date(secret.setAt, { dateStyle: 'medium', timeStyle: 'short' }),
                    }),
            },
          ]),
      {
        value: 'value',
        label: t('admin.sso.new'),
        hint: storable ? t('admin.smtp.newHint') : reasonText(secrets?.reason),
        disabled: !storable,
      },
      { value: 'ref', label: t('admin.smtp.ref'), hint: t('admin.sso.refHint') },
      {
        value: 'none',
        label: t('admin.sso.noSecret'),
        hint: t(secret === undefined ? 'admin.sso.noSecretHint' : 'admin.sso.noSecretStored'),
      },
    ];
  }
</script>

<div>
  <p>{t('admin.sso.callback')} <code>{callback}</code></p>
  <p>{t('admin.sso.emergency')}</p>
</div>
<SettingsForm {...props} group={oidc} resetWhat="admin.sso.reset">
  {#snippet fields(draft: OidcDraft, errors: FieldErrors, edited: (name: string) => void)}
    <Input
      keepHint
      label={t('admin.sso.name')}
      hint={t('admin.sso.nameHint')}
      name="name"
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      error={errors['name']?.() ?? ''}
      oninput={() => {
        edited('name');
      }}
      bind:value={draft.name}
    />
    <Input
      keepHint
      label={t('admin.sso.issuer')}
      hint={t('admin.sso.issuerHint')}
      name="issuer"
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      inputmode="url"
      error={errors['issuer']?.() ?? ''}
      oninput={() => {
        edited('issuer');
      }}
      bind:value={draft.issuer}
    />
    <Input
      keepHint
      label={t('admin.sso.clientId')}
      hint={t('admin.sso.clientIdHint')}
      name="client_id"
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      error={errors['client_id']?.() ?? ''}
      oninput={() => {
        edited('client_id');
      }}
      bind:value={draft.clientId}
    />
    {#if draft.secret?.problem !== undefined}
      <p>{t('admin.sso.unusable', { reason: draft.secret.problem() })}</p>
    {/if}
    <RadioGroup
      label={t('admin.sso.secret')}
      name="client_secret"
      options={secretOptions(draft)}
      error={errors['client_secret']?.() ?? ''}
      onchange={() => {
        edited('client_secret');
        // What was typed for another choice is not kept.
        draft.value = '';
      }}
      bind:value={draft.secretFrom}
    />
    {#if draft.secretFrom === 'value'}
      <Input
        keepHint
        label={t('admin.sso.value')}
        hint={receiver(draft)}
        name="client_secret/value"
        type="password"
        autocomplete="new-password"
        error={errors['client_secret/value']?.() ?? ''}
        oninput={() => {
          edited('client_secret/value');
        }}
        bind:value={draft.value}
      />
    {:else if draft.secretFrom === 'ref'}
      <Input
        keepHint
        label={t('admin.smtp.refName')}
        hint={[t('admin.sso.refNameHint', { prefix: SECRET_PREFIX }), receiver(draft)]
          .join(' ')
          .trim()}
        name="client_secret/ref"
        autocomplete="off"
        autocapitalize="off"
        spellcheck={false}
        error={errors['client_secret/ref']?.() ?? ''}
        oninput={() => {
          edited('client_secret/ref');
        }}
        bind:value={draft.ref}
      />
    {/if}
    <Input
      keepHint
      label={t('admin.sso.scopes')}
      hint={t('admin.sso.scopesHint')}
      name="scopes"
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      error={errors['scopes']?.() ?? ''}
      oninput={() => {
        edited('scopes');
      }}
      bind:value={draft.scopes}
    />
    <RadioGroup
      label={t('admin.sso.provisioning')}
      name="provisioning"
      options={PROVISIONINGS.map((one) => ({
        value: one,
        label: provisioningText(one),
        hint: t(one === 'create' ? 'admin.sso.createHint' : 'admin.sso.linkedOnlyHint'),
      }))}
      error={errors['provisioning']?.() ?? ''}
      onchange={() => {
        edited('provisioning');
      }}
      bind:value={draft.provisioning}
    />
    <p>{t('admin.sso.rolesAbout')}</p>
    <Input
      keepHint
      label={t('admin.sso.claim')}
      hint={t('admin.sso.claimHint')}
      name="groups_claim"
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      error={errors['groups_claim']?.() ?? ''}
      oninput={() => {
        edited('groups_claim');
        edited('roles');
      }}
      bind:value={draft.claim}
    />
    {#each ROLES as role, n (role)}
      <Textarea
        keepHint
        label={t(ROLE_TEXTS[role])}
        hint={t(role === 'user' ? 'admin.sso.usersHint' : 'admin.sso.groupsHint')}
        name={n === 0 ? 'roles' : `roles-${role}`}
        rows={3}
        autocapitalize="off"
        spellcheck={false}
        error={n === 0 ? (errors['roles']?.() ?? '') : ''}
        oninput={() => {
          edited('roles');
          edited('groups_claim');
        }}
        bind:value={draft.groups[role]}
      />
    {/each}
    <StatusMessage kind="status" message={mapsNoAdmin(draft) ? t('admin.sso.noAdmins') : ''} />
  {/snippet}
</SettingsForm>

<style>
  div {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
  }

  p {
    margin: 0;
    max-width: var(--k-prose-measure);
    overflow-wrap: anywhere;
  }
</style>
