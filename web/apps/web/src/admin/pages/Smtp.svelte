<script lang="ts">
  import { Input, RadioGroup, Select } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import type { FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import { SECRET_PREFIX } from '../secret-field.ts';
  import { readSecrets, reasonText, type SecretsStatus } from '../secrets.ts';
  import SettingsForm from '../SettingsForm.svelte';
  import { MAX_PORT, SECURITIES, SECURITY_TEXTS, smtp, type SmtpDraft } from '../smtp.ts';

  let props: AdminPageProps = $props();

  /** Whether a password can be stored. Without an answer it is offered: the server decides. */
  let secrets = $state.raw<SecretsStatus | undefined>();
  const storable = $derived(secrets?.writable !== false);

  onMount(async () => {
    const found = await readSecrets(props.session);
    secrets = found.kind === 'read' ? found.status : undefined;
  });

  /** Who gets a new password, typed in or from a variable: somebody else may have changed the server (#383). */
  function receiver(draft: SmtpDraft): string {
    const { host, security } = smtp.toValue(draft);
    return host === ''
      ? ''
      : t('admin.smtp.valueHint', {
          host,
          port: draft.port,
          security: t(SECURITY_TEXTS[security]),
        });
  }

  function passwordOptions(
    draft: SmtpDraft,
  ): { value: string; label: string; hint?: string; disabled?: boolean }[] {
    const { secret } = draft;
    return [
      {
        value: 'none',
        label: t('admin.smtp.noLogin'),
        hint: secret === undefined ? '' : t('admin.smtp.noLoginHint'),
      },
      ...(secret === undefined
        ? []
        : [
            {
              value: 'stored',
              label: t('admin.smtp.keep'),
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
        label: t('admin.smtp.new'),
        hint: storable ? t('admin.smtp.newHint') : reasonText(secrets?.reason),
        disabled: !storable,
      },
      { value: 'ref', label: t('admin.smtp.ref'), hint: t('admin.smtp.refHint') },
    ];
  }
</script>

<SettingsForm {...props} group={smtp} resetWhat="admin.smtp.reset">
  {#snippet fields(draft: SmtpDraft, errors: FieldErrors, edited: (name: string) => void)}
    <Input
      keepHint
      label={t('admin.smtp.host')}
      hint={t('admin.smtp.hostHint')}
      name="host"
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      error={errors['host']?.() ?? ''}
      oninput={() => {
        edited('host');
      }}
      bind:value={draft.host}
    />
    <Select
      keepHint
      label={t('admin.smtp.security')}
      hint={t('admin.smtp.securityHint')}
      name="security"
      options={SECURITIES.map((one) => ({ value: one, label: t(SECURITY_TEXTS[one]) }))}
      error={errors['security']?.() ?? ''}
      onchange={() => {
        edited('security');
      }}
      bind:value={draft.security}
    />
    <Input
      keepHint
      label={t('admin.smtp.port')}
      hint={t('admin.smtp.portHint', { max: String(MAX_PORT) })}
      name="port"
      inputmode="numeric"
      autocomplete="off"
      error={errors['port']?.() ?? ''}
      oninput={() => {
        edited('port');
      }}
      bind:value={draft.port}
    />
    {#if draft.secret?.problem !== undefined}
      <p>{t('admin.smtp.unusable', { reason: draft.secret.problem() })}</p>
    {/if}
    <RadioGroup
      label={t('admin.smtp.password')}
      name="password"
      options={passwordOptions(draft)}
      error={errors['password']?.() ?? ''}
      onchange={() => {
        edited('password');
        edited('security');
        // What was typed for another choice is not kept.
        draft.value = '';
      }}
      bind:value={draft.passwordFrom}
    />
    {#if draft.passwordFrom !== 'none'}
      <Input
        label={t('admin.smtp.username')}
        name="username"
        autocomplete="off"
        autocapitalize="off"
        spellcheck={false}
        error={errors['username']?.() ?? ''}
        oninput={() => {
          edited('username');
        }}
        bind:value={draft.username}
      />
    {/if}
    {#if draft.passwordFrom === 'value'}
      <Input
        keepHint
        label={t('admin.smtp.value')}
        hint={receiver(draft)}
        name="password/value"
        type="password"
        autocomplete="new-password"
        error={errors['password/value']?.() ?? ''}
        oninput={() => {
          edited('password/value');
        }}
        bind:value={draft.value}
      />
    {:else if draft.passwordFrom === 'ref'}
      <Input
        keepHint
        label={t('admin.smtp.refName')}
        hint={[t('admin.smtp.refNameHint', { prefix: SECRET_PREFIX }), receiver(draft)]
          .join(' ')
          .trim()}
        name="password/ref"
        autocomplete="off"
        autocapitalize="off"
        spellcheck={false}
        error={errors['password/ref']?.() ?? ''}
        oninput={() => {
          edited('password/ref');
        }}
        bind:value={draft.ref}
      />
    {/if}
    <Input
      keepHint
      label={t('admin.smtp.from')}
      hint={t('admin.smtp.fromHint')}
      name="from"
      type="email"
      autocomplete="off"
      error={errors['from']?.() ?? ''}
      oninput={() => {
        edited('from');
      }}
      bind:value={draft.from}
    />
    <Input
      keepHint
      label={t('admin.smtp.fromName')}
      hint={t('admin.smtp.fromNameHint')}
      name="from_name"
      autocomplete="off"
      error={errors['from_name']?.() ?? ''}
      oninput={() => {
        edited('from_name');
      }}
      bind:value={draft.fromName}
    />
  {/snippet}
</SettingsForm>

<style>
  p {
    margin: 0;
  }
</style>
