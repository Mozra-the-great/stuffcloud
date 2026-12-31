<script lang="ts">
  import { Button, Textarea } from '@mozra-the-great/kern';
  import type { Desk } from '../../account/desk/desk.svelte.ts';
  import Step from '../../account/desk/Step.svelte';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import StepUp from '../../account/second-factor/StepUp.svelte';
  import type { SessionStore } from '../../account/session.ts';
  import { t } from '../../i18n/pages/reports.ts';
  import type { FieldErrors } from '../groups.ts';
  import { banOwner, MAX_NOTE, type Case } from '../reports.ts';
  import { firstOf, refusedTexts, tooLong } from './fields.ts';

  /** Disables the account behind a reported site (#55, ADR 0084). The server wants a session that has just confirmed its password. */
  interface Props {
    session: SessionStore;
    desk: Desk<Case>;
    /** Whose password that is. */
    login: string;
    found: Case;
    /** Whose account it is about. */
    owner: string;
    onsignedout: () => void;
    /** Back to the reports about the site. */
    oncancel: () => void;
    /** Back to the list, which is read again when something may have changed. */
    onback: (changed: boolean) => Promise<void>;
  }

  let { session, desk, login, found, owner, onsignedout, oncancel, onback }: Props = $props();

  const uid = $props.id();
  let reason = $state('');
  let errors = $state.raw<FieldErrors>({});
  let confirming = $state(false);

  async function show(now: boolean): Promise<void> {
    confirming = now;
    await desk.arrive();
  }

  function check(): string | undefined {
    desk.clear();
    errors =
      reason.trim() === ''
        ? { reason: (): string => t('reports.banReasonMissing') }
        : tooLong({ reason });
    return firstOf(errors);
  }

  async function ban(): Promise<string | undefined> {
    const answer = await banOwner(session, found, reason);
    if (desk.closed()) {
      return undefined;
    }
    if (answer.kind === 'step-up-needed') {
      await show(true);
      return undefined;
    }
    if (answer.kind === 'done' || answer.kind === 'still-served') {
      await onback(true);
      if (answer.kind === 'done') {
        desk.result = (): string => t('reports.doneBanned', { login: owner });
      } else {
        desk.notice = (): string => t('list.stillServed');
      }
      return undefined;
    }
    await show(false);
    if (answer.kind === 'not-banned') {
      desk.notice = (): string => t('reports.notBanned');
      return undefined;
    }
    const wrong = answer.kind === 'fields' ? refusedTexts(answer.fields) : undefined;
    if (wrong !== undefined) {
      errors = wrong;
      return firstOf(wrong);
    }
    await desk.stop(answer, { unreachable: () => t('reports.unsure') });
    if (answer.kind === 'gone') {
      await onback(false);
    }
    return undefined;
  }
</script>

{#if confirming}
  <StepUp
    {session}
    {login}
    notify={(text) => {
      desk.notice = text;
    }}
    onconfirmed={async () => {
      await ban();
    }}
    onsignedout={async () => {
      onsignedout();
      await Promise.resolve();
    }}
    oncancel={() => {
      desk.clear();
      void show(false);
    }}
  />
{:else}
  <Step {desk} title={t('reports.askBan', { login: owner })}>
    <p id="{uid}-what">{t('reports.whatBan', { login: owner })}</p>
    <AccountForm
      labelledby="{uid}-what"
      danger
      submit={t('reports.ban')}
      working={t('factor.working')}
      {check}
      send={ban}
    >
      <Textarea
        keepHint
        label={t('reports.banReason')}
        hint={t('reports.banReasonHint', { max: MAX_NOTE })}
        name="reason"
        rows={3}
        error={errors['reason']?.() ?? ''}
        oninput={() => {
          errors = {};
        }}
        bind:value={reason}
      />
    </AccountForm>
    <div>
      <Button
        variant="secondary"
        onclick={() => {
          desk.clear();
          oncancel();
        }}
      >
        {t('factor.cancel')}
      </Button>
    </div>
  </Step>
{/if}
