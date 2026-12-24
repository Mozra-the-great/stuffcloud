<script lang="ts">
  import { Input, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import { focusField } from '../../account/focus.ts';
  import { readProfile } from '../../account/offers.ts';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import StepUp from '../../account/second-factor/StepUp.svelte';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import Once from '../../account/desk/Once.svelte';
  import Step from '../../account/desk/Step.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import { createResetLink, type Link } from '../links.ts';
  import type { AdminPageProps } from '../pages.ts';
  import { isLogin } from '../resources.ts';

  /** A link with which somebody sets a new password, for a server that sends no mail. */
  let { session, login, headingId, onsignedout, onforbidden }: AdminPageProps = $props();

  type Phase = 'form' | 'step-up' | Link;

  // The API has no list here; the desk keeps what the page says and where the focus goes.
  const desk = new Desk<never>(
    () => Promise.resolve({ kind: 'read', items: [] }),
    () => ({ onsignedout, onforbidden }),
  );

  let phase = $state.raw<Phase>('form');
  let account = $state('');
  let error = $state<'admin.resetLink.invalid' | 'admin.resetLink.unknown' | undefined>();
  let box: HTMLElement | undefined = $state();

  onMount(() => (): void => {
    desk.close();
  });

  async function show(next: Phase): Promise<void> {
    phase = next;
    await desk.arrive();
  }

  async function create(): Promise<string | undefined> {
    desk.clear();
    const answer = await createResetLink(session, account.trim());
    if (desk.closed()) {
      if (answer.kind === 'link') {
        toast.warn(t('once.left'), { duration: 0 });
      }
      return undefined;
    }
    if (answer.kind === 'link') {
      await show(answer);
      return undefined;
    }
    if (answer.kind === 'step-up-needed') {
      phase = 'step-up';
      return undefined;
    }
    // The password is confirmed, or was not needed: what is left is in the form.
    phase = 'form';
    await tick();
    if (answer.kind === 'gone') {
      error = 'admin.resetLink.unknown';
      return 'account';
    }
    if (answer.kind === 'forbidden') {
      // The server says the same about an account whose links it does not make and about a role that was
      // taken away.
      const profile = await readProfile(session);
      if (desk.closed()) {
        return undefined;
      }
      if (profile === undefined) {
        await desk.stop({ kind: 'unreachable' }, {});
      } else if (profile.role === 'admin') {
        desk.notice = () => t('admin.resetLink.host');
      } else {
        onforbidden();
      }
      return undefined;
    }
    await desk.stop(answer, { unreachable: () => t('admin.resetLink.lost') });
    return undefined;
  }
</script>

<div bind:this={box}>
  {#if phase === 'form'}
    <Step {desk} title={t('admin.resetLink.new')}>
      <p>{t('admin.resetLink.what')}</p>
      <AccountForm
        labelledby={headingId}
        submit={t('admin.resetLink.create')}
        working={t('factor.working')}
        check={() => {
          error = isLogin(account.trim()) ? undefined : 'admin.resetLink.invalid';
          return error === undefined ? undefined : 'account';
        }}
        send={create}
      >
        <Input
          keepHint
          label={t('admin.resetLink.login')}
          hint={t('admin.resetLink.hint')}
          name="account"
          autocomplete="off"
          autocapitalize="none"
          spellcheck="false"
          error={error === undefined ? '' : t(error)}
          oninput={() => {
            error = undefined;
          }}
          bind:value={account}
        />
      </AccountForm>
    </Step>
  {:else if phase === 'step-up'}
    <StepUp
      {session}
      {login}
      notify={(next: (() => string) | undefined) => {
        desk.notice = next;
      }}
      onconfirmed={async () => {
        const wrong = await create();
        if (wrong !== undefined) {
          await tick();
          focusField(box, wrong);
        } else if (phase === 'form') {
          await desk.arrive();
        }
      }}
      onsignedout={async () => {
        onsignedout();
        await tick();
      }}
      oncancel={() => {
        desk.clear();
        void show('form');
      }}
    />
  {:else}
    <Once
      {desk}
      title={t('admin.resetLink.ready', { login: account.trim() })}
      what={t('admin.resetLink.readyWhat', {
        date: i18n.date(phase.expires, { dateStyle: 'medium', timeStyle: 'short' }),
      })}
      value={phase.link}
      copy={t('once.copyLink')}
      name={t('once.link')}
      ondone={() => {
        account = '';
        void show('form');
      }}
    />
  {/if}
  <StatusMessage kind="alert" message={desk.notice?.() ?? ''} />
</div>

<style>
  div {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
    overflow-wrap: anywhere;
  }
</style>
