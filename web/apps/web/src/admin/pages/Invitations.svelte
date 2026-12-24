<script lang="ts">
  import { Button, Input, Table, toast } from '@mozra-the-great/kern';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import Ask from '../../account/desk/Ask.svelte';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Once from '../../account/desk/Once.svelte';
  import Step from '../../account/desk/Step.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import { actorText } from '../actor.ts';
  import { errorsOf } from '../compare.ts';
  import { wholeNumber, type FieldErrors } from '../groups.ts';
  import {
    createInvitation,
    DEFAULT_HOURS,
    MAX_HOURS,
    readInvitations,
    withdrawInvitation,
    type Invitation,
    type Link,
  } from '../links.ts';
  import type { AdminPageProps } from '../pages.ts';

  /** The pending invitations; the link of a new one is shown once. */
  let { session, onsignedout, onforbidden }: AdminPageProps = $props();

  type Phase = 'list' | { readonly withdraw: Invitation } | { readonly created: Link };

  const uid = $props.id();
  const desk = new Desk<Invitation>(
    () => readInvitations(session),
    () => ({ onsignedout, onforbidden }),
  );
  const invalid = {
    email: (): string => t('admin.invite.emailInvalid'),
    expires_in_hours: (): string => t('admin.invite.hoursInvalid', { max: MAX_HOURS }),
  };

  let phase = $state.raw<Phase>('list');
  let email = $state('');
  let hours = $state(String(DEFAULT_HOURS));
  let errors = $state.raw<FieldErrors>({});

  const dateText = (date: Date): string =>
    i18n.date(date, { dateStyle: 'medium', timeStyle: 'short' });
  const whom = (invitation: Invitation): string => invitation.email ?? t('admin.invite.everybody');

  /** Who made it, and with which credential when that is known. */
  function maker({ by, actor }: Invitation): string {
    if (by === undefined) {
      return t('admin.invite.operator');
    }
    return actor === undefined ? by : actorText(actor, by);
  }

  async function show(next: Phase): Promise<void> {
    phase = next;
    await desk.arrive();
  }

  function check(): string | undefined {
    const count = wholeNumber(hours);
    errors = count >= 1 && count <= MAX_HOURS ? {} : { expires_in_hours: invalid.expires_in_hours };
    return Object.keys(errors)[0];
  }

  async function create(): Promise<string | undefined> {
    desk.clear();
    const answer = await createInvitation(session, email.trim(), wholeNumber(hours));
    if (desk.closed()) {
      if (answer.kind === 'link') {
        toast.warn(t('once.left'), { duration: 0 });
      }
      return undefined;
    }
    if (answer.kind === 'link') {
      email = '';
      await show({ created: answer });
      return undefined;
    }
    const wrong = answer.kind === 'fields' ? errorsOf({ invalid }, answer.fields) : undefined;
    if (wrong !== undefined) {
      errors = wrong;
      return Object.keys(wrong)[0];
    }
    await desk.stop(
      answer,
      { limit: () => t('admin.invite.limit') },
      (before, now) => () =>
        t(
          now.some(({ id }) => before.every((known) => known.id !== id))
            ? 'admin.invite.lostNew'
            : 'list.notDone',
        ),
    );
    return undefined;
  }

  async function withdraw({ id }: Invitation): Promise<void> {
    const answer = await withdrawInvitation(session, id);
    const done = (): string => t('admin.invite.withdrawn');
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      desk.result = done;
      await desk.load();
    } else {
      await desk.stop(
        answer,
        {},
        (_before, now) => () =>
          now.some((one) => one.id === id) ? t('list.notDone') : t('admin.invite.withdrawn'),
      );
    }
    await show('list');
  }
</script>

<DeskFrame {desk}>
  {#snippet children(items: readonly Invitation[])}
    {#if phase === 'list'}
      <Step {desk} title={t('admin.invite.pending')}>
        <Table
          stack
          caption={t('admin.invite.pending')}
          captionHidden
          empty={t('admin.invite.none')}
          columns={[
            { key: 'id', label: t('admin.invite.number'), rowHeader: true },
            { key: 'whom', label: t('admin.invite.whom') },
            { key: 'by', label: t('admin.invite.madeBy') },
            { key: 'created', label: t('list.created') },
            { key: 'expires', label: t('list.expires') },
            { key: 'invitation', label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((invitation) => ({
            id: String(invitation.id),
            whom: whom(invitation),
            by: maker(invitation),
            created: dateText(invitation.created),
            expires: dateText(invitation.expires),
            invitation,
          }))}
        >
          {#snippet cell({ row, column, value })}
            {#if column.key === 'invitation'}
              <Button
                variant="secondary"
                size="sm"
                aria-label={t('admin.invite.withdrawOne', { id: row.id })}
                onclick={() => {
                  desk.clear();
                  void show({ withdraw: row.invitation });
                }}
              >
                {t('admin.invite.withdraw')}
              </Button>
            {:else}
              {value}
            {/if}
          {/snippet}
        </Table>
        <h2 id="{uid}-new">{t('admin.invite.new')}</h2>
        <p>{t('admin.invite.newWhat')}</p>
        <AccountForm
          labelledby="{uid}-new"
          submit={t('admin.invite.create')}
          working={t('factor.working')}
          {check}
          send={create}
        >
          <Input
            keepHint
            label={t('admin.invite.email')}
            hint={t('admin.invite.emailHint')}
            type="email"
            name="email"
            autocomplete="off"
            error={errors['email']?.() ?? ''}
            oninput={() => {
              errors = { ...errors, email: undefined };
            }}
            bind:value={email}
          />
          <Input
            keepHint
            label={t('admin.invite.hours')}
            hint={t('admin.invite.hoursHint', { max: MAX_HOURS })}
            name="expires_in_hours"
            inputmode="numeric"
            autocomplete="off"
            error={errors['expires_in_hours']?.() ?? ''}
            oninput={() => {
              errors = { ...errors, expires_in_hours: undefined };
            }}
            bind:value={hours}
          />
        </AccountForm>
      </Step>
    {:else if 'withdraw' in phase}
      {@const { withdraw: invitation } = phase}
      <Ask
        {desk}
        title={t('admin.invite.ask', { id: String(invitation.id) })}
        what={t('admin.invite.askWhat', { whom: whom(invitation) })}
        action={t('admin.invite.withdraw')}
        onconfirm={() => withdraw(invitation)}
        oncancel={() => void show('list')}
      />
    {:else}
      <Once
        {desk}
        title={t('admin.invite.ready')}
        what={t('admin.invite.readyWhat', { date: dateText(phase.created.expires) })}
        value={phase.created.link}
        copy={t('once.copyLink')}
        name={t('once.link')}
        ondone={() => {
          void show('list');
          void desk.load();
        }}
      />
    {/if}
  {/snippet}
</DeskFrame>

<style>
  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }
</style>
