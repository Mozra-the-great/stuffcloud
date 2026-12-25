<script lang="ts" generics="Item">
  import { Button, Input } from '@mozra-the-great/kern';
  import { amountText } from '../../account/amount.ts';
  import type { Desk, Text } from '../../account/desk/desk.svelte.ts';
  import type { FieldErrors } from '../../account/desk/lists.ts';
  import Step from '../../account/desk/Step.svelte';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import type { SessionStore } from '../../account/session.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import {
    draftOf,
    LIMITS,
    MEGABYTE,
    ownLimits,
    putLimits,
    readLimits,
    sameLimits,
    wrongLimits,
    type AccountLimits,
  } from '../limits.ts';

  /** The limits of one account: what it uses, and a number of its own for each, or the one of every account. */
  interface Props {
    desk: Desk<Item>;
    session: SessionStore;
    /** Whose limits these are. */
    login: string;
    limits: AccountLimits;
    /** Shows the list again; what became of it is said there. */
    onback: () => Promise<void>;
  }

  let { desk, session, login, limits, onback }: Props = $props();

  const uid = $props.id();
  // svelte-ignore state_referenced_locally
  const draft = $state(draftOf(limits));
  let errors = $state<FieldErrors>({});

  function doneText(): Text {
    // The text outlives this step, and its props with it.
    const name = login;
    return () => t('admin.limits.done', { login: name });
  }

  async function save(): Promise<undefined> {
    desk.clear();
    const own = ownLimits(draft);
    const answer = await putLimits(session, login, own, limits);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      desk.result = doneText();
    } else if (answer.kind === 'unreachable') {
      // The limits themselves say whether it was done.
      const now = await readLimits(session, login);
      if (now.kind !== 'read') {
        desk.notice = () => t('list.lost');
      } else if (sameLimits(now.limits.own, own)) {
        desk.result = doneText();
      } else {
        desk.notice = () => t('list.notDone');
      }
    } else {
      await desk.stop(answer, {});
    }
    if (!desk.closed()) {
      await onback();
    }
  }
</script>

<Step {desk} title={t('admin.limits.of', { login })}>
  <p id="{uid}-now">
    {t('admin.limits.now', { used: limits.sites, count: limits.now.sites })}
    {t('admin.limits.storageNow', {
      used: amountText(limits.bytes),
      most: amountText(limits.now.storage_megabytes * MEGABYTE),
    })}
  </p>
  <p>{t('admin.limits.about')}</p>
  <AccountForm
    labelledby="{uid}-now"
    submit={t('admin.limits.save')}
    working={t('factor.working')}
    check={() => {
      errors = wrongLimits(draft);
      return LIMITS.find(({ name }) => errors[name] !== undefined)?.name;
    }}
    send={save}
  >
    {#each LIMITS as { name, label, min, max } (name)}
      <Input
        keepHint
        label={t(label)}
        hint={limits.own[name] === null
          ? t('admin.limits.hintNow', { min, max, now: limits.now[name] })
          : t('admin.limits.hint', { min, max })}
        {name}
        inputmode="numeric"
        autocomplete="off"
        error={errors[name]?.() ?? ''}
        oninput={() => {
          errors = { ...errors, [name]: undefined };
        }}
        bind:value={draft[name]}
      />
    {/each}
  </AccountForm>
  <div>
    <Button
      variant="secondary"
      disabled={desk.working}
      onclick={() => {
        desk.clear();
        void onback();
      }}
    >
      {t('factor.cancel')}
    </Button>
  </div>
</Step>
