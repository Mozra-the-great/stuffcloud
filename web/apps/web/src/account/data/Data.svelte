<script lang="ts">
  import { Button, saveBlob, toast } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import { HOME_PATH } from '../../app/routes.ts';
  import { t } from '../../i18n/pages/data.ts';
  import { Desk, type Text } from '../desk/desk.svelte.ts';
  import DeskFrame from '../desk/DeskFrame.svelte';
  import type { ListResult } from '../desk/lists.ts';
  import Step from '../desk/Step.svelte';
  import { failureText } from '../failure.ts';
  import { readFeatures, readProfile } from '../offers.ts';
  import { ACCOUNT_PATH, ADMIN_PATH, DATA_PATH, LOGIN_PATH, loginPath } from '../paths.ts';
  import StepUp from '../second-factor/StepUp.svelte';
  import { loginOf, sharedSession, type SessionStore } from '../session.ts';
  import {
    askDeletion,
    copyName,
    deleteAccount,
    fateOf,
    fetchCopy,
    signedInAsAnother,
    type DeletionResult,
    type Goes,
  } from './data.ts';
  import Deletion from './Deletion.svelte';

  /** A copy of the own account, and its deletion (#41, ADR 0045). */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Task = 'copy' | 'delete';
  interface Account {
    readonly login: string;
    /** Whether this server sends mail. */
    readonly mail: boolean;
  }
  type Phase =
    | 'start'
    | 'last-admin'
    | 'site-files-remain'
    | { readonly kind: 'step-up'; readonly task: Task }
    | { readonly kind: 'confirm'; readonly goes: Goes }
    /** The account is deleted (perhaps not yet its sites), or it is not certain. There is nothing to go back to. */
    | { readonly kind: 'deleted' | 'still-served' | 'left' | 'unknown'; readonly goes: Goes };

  const navigate = getNavigate();
  let phase = $state.raw<Phase>('start');
  let task = $state<Task>('copy');
  /** A deletion got no answer: a session that is gone may then be its work. */
  let lost: Goes | undefined;
  let forbidden = $state(false);
  /** The account has to set up a second factor first (ADR 0077): until then it can be deleted, and not copied. */
  let held = $state(false);
  let copyHeading: HTMLElement | undefined = $state();
  let deleteHeading: HTMLElement | undefined = $state();

  async function read(): Promise<ListResult<Account>> {
    const view = await session.read();
    if (view === undefined) {
      return { kind: 'unreachable' };
    }
    // The page of the login leads on to the one that says why an account is locked (ADR 0080).
    if (loginOf(view) === undefined || view.kind === 'factor-overdue') {
      return { kind: 'signed-out' };
    }
    held = view.kind === 'factor-missing';
    const [profile, features] = await Promise.all([readProfile(session), readFeatures(session)]);
    return profile === undefined
      ? { kind: 'unreachable' }
      : { kind: 'read', items: [{ login: profile.login, mail: features?.mail === true }] };
  }

  /** The session is gone: by a deletion without an answer, or for another reason. */
  async function signedOut(): Promise<void> {
    // Somebody else is signed in by now: that ended the session, not the deletion, and the account was still there.
    const switched = lost !== undefined && (await signedInAsAnother(session, lost.login));
    if (lost === undefined || switched) {
      navigate(loginPath(DATA_PATH), { replace: true });
    } else {
      desk.clear();
      await show({ kind: 'left', goes: lost });
    }
  }

  const desk = new Desk<Account>(read, () => ({
    onsignedout: () => void signedOut(),
    onforbidden: () => {
      forbidden = true;
    },
  }));

  async function show(to: Phase): Promise<void> {
    phase = to;
    await desk.arrive();
  }

  /** Back to the start, at the part the visitor was in. */
  async function back(to: Task): Promise<void> {
    phase = 'start';
    await tick();
    (to === 'copy' ? copyHeading : deleteHeading)?.focus();
  }

  async function copy(): Promise<void> {
    desk.clear();
    task = 'copy';
    const answer = await fetchCopy(session);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'copy') {
      const saved = saveBlob(copyName(new Date()), answer.file);
      if (saved.ok) {
        const { name } = saved;
        const { incomplete, reasons } = answer;
        if (incomplete) {
          desk.notice = () =>
            [t('data.copy.incomplete', { name }), ...reasons.map((reason) => t(reason))].join(' ');
        } else {
          desk.result = () => t('data.copy.done', { name });
        }
      } else {
        desk.notice = () => t('data.copy.notSaved');
      }
    } else if (answer.kind === 'broken') {
      desk.notice = () => t('data.copy.broken');
    } else if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', task: 'copy' };
    } else {
      await desk.stop(
        answer,
        answer.kind === 'wait'
          ? { wait: () => t('data.copy.wait', { wait: failureText(answer) }) }
          : {},
      );
    }
  }

  /** Asks the server what would go, and then the visitor. */
  async function review(): Promise<void> {
    desk.clear();
    task = 'delete';
    const answer = await askDeletion(session);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await show({ kind: 'confirm', goes: answer });
    } else {
      await refuse(answer);
    }
  }

  async function refuse(answer: Exclude<DeletionResult, Goes>): Promise<void> {
    if (answer.kind === 'last-admin' || answer.kind === 'site-files-remain') {
      await show(answer.kind);
    } else if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', task: 'delete' };
    } else {
      await back('delete');
      await desk.stop(answer.kind === 'own-account' ? { kind: 'refused' } : answer, {});
    }
  }

  async function apply(goes: Goes): Promise<void> {
    const answer = await deleteAccount(session, goes);
    if (desk.closed()) {
      // They asked for it, so it is said wherever they are now.
      if (answer.kind === 'done') {
        toast.ok(t('data.end.deleted'), { duration: 0 });
      } else if (answer.kind === 'still-served') {
        toast.warn(`${t('data.end.deleted')}. ${t('data.end.sites')}`, { duration: 0 });
      } else if (answer.kind === 'unreachable') {
        toast.warn(t('data.end.left'), { duration: 0 });
      }
    } else if (answer.kind === 'done') {
      await show({ kind: 'deleted', goes: answer });
    } else if (answer.kind === 'still-served') {
      await show({ kind: 'still-served', goes });
    } else if (answer.kind === 'unreachable') {
      lost = goes;
      await settle(goes);
    } else if (answer.kind === 'changed') {
      // It is not the account that was asked about, or no longer as it was: the question is asked anew.
      await review();
      if (typeof phase === 'object' && phase.kind === 'confirm') {
        desk.notice = () => t('data.delete.changed');
      }
    } else {
      // The confirmation can have run out meanwhile; what would go is asked again after the new one.
      await refuse(answer);
    }
  }

  /** After a deletion without an answer: the session says what became of the account. */
  async function settle(goes: Goes): Promise<void> {
    const fate = await fateOf(session, goes.login);
    if (desk.closed()) {
      return;
    }
    if (fate === 'there') {
      desk.notice = () => t('data.delete.still');
      await show({ kind: 'confirm', goes });
    } else {
      await show({ kind: fate, goes });
    }
  }

  const ended = $derived(
    typeof phase === 'object' && phase.kind !== 'step-up' && phase.kind !== 'confirm',
  );
</script>

<section class="page">
  <h1 class="page-title">{t('data.title')}</h1>
  {#if forbidden}
    <p role="alert">{failureText({ kind: 'refused' })}</p>
  {:else}
    <DeskFrame {desk}>
      {#snippet children([account]: readonly Account[])}
        {@const mail = account?.mail === true}
        {#if phase === 'start'}
          {#if !held}
            <p>{t('data.about')}</p>
            <div class="part">
              <h2 tabindex="-1" bind:this={copyHeading}>{t('data.copy.title')}</h2>
              <p>{t('data.copy.what')}</p>
              <ul>
                <li>{t('data.copy.profile')}</li>
                <li>{t('data.copy.factors')}</li>
                <li>{t('data.copy.access')}</li>
                <li>{t('data.copy.sites')}</li>
                <li>{t('data.copy.log')}</li>
              </ul>
              <p>{t('data.copy.not')}</p>
              <p>{t('data.copy.care')}</p>
              <div>
                <Button
                  loading={desk.working && task === 'copy'}
                  loadingLabel={t('data.copy.working')}
                  disabled={desk.working}
                  onclick={() => void desk.run(copy)}
                >
                  {t('data.copy.get')}
                </Button>
              </div>
            </div>
          {/if}
          <div class="part">
            <h2 tabindex="-1" bind:this={deleteHeading}>{t('data.delete.title')}</h2>
            <p>{t('data.delete.what')}</p>
            {#if !held}
              <p>{t('data.delete.copyFirst')}</p>
            {/if}
            <div>
              <Button
                variant="danger"
                loading={desk.working && task === 'delete'}
                loadingLabel={t('factor.working')}
                disabled={desk.working}
                onclick={() => void desk.run(review)}
              >
                {t('data.delete.start')}
              </Button>
            </div>
          </div>
        {:else if phase === 'last-admin' || phase === 'site-files-remain'}
          {@const files = phase === 'site-files-remain'}
          <Step {desk} title={t(files ? 'data.files.title' : 'data.last.title')}>
            <p>{t(files ? 'data.files.why' : 'data.last.why')}</p>
            <p>{t(files ? 'data.files.way' : 'data.last.way')}</p>
            {#if !files}
              <p><a href="{ADMIN_PATH}/users">{t('data.last.people')}</a></p>
            {/if}
            <div>
              <Button variant="secondary" onclick={() => void back('delete')}>
                {t('data.last.back')}
              </Button>
            </div>
          </Step>
        {:else if phase.kind === 'step-up'}
          {@const { task: next } = phase}
          <StepUp
            {session}
            login={account?.login ?? ''}
            notify={(text: Text | undefined) => {
              desk.notice = text;
            }}
            onconfirmed={async () => {
              if (next === 'copy') {
                await back('copy');
                await desk.run(copy);
              } else {
                await review();
              }
            }}
            onsignedout={signedOut}
            oncancel={() => {
              desk.clear();
              void back(next);
            }}
          />
        {:else if phase.kind === 'confirm'}
          {@const { goes } = phase}
          <!-- What was typed for one question does not answer the next one. -->
          {#key goes}
            <Deletion
              {desk}
              {goes}
              warning={t('data.delete.final')}
              mail={mail && goes.email !== undefined
                ? t('data.delete.mail', { email: goes.email })
                : undefined}
              onconfirm={() => apply(goes)}
              oncancel={() => {
                desk.clear();
                void back('delete');
              }}
            />
          {/key}
        {:else if phase.kind === 'unknown'}
          {@const { goes } = phase}
          <Step {desk} title={t('data.end.unknown')}>
            <p>{t('data.end.unknownWhy')}</p>
            <div>
              <Button
                loading={desk.working}
                loadingLabel={t('factor.working')}
                onclick={() => void desk.run(() => settle(goes))}
              >
                {t('data.end.look')}
              </Button>
            </div>
          </Step>
        {:else}
          {@const { kind, goes } = phase}
          <Step {desk} title={t(kind === 'left' ? 'data.end.likely' : 'data.end.deleted')}>
            <p>
              {t(kind === 'left' ? 'data.end.likelyWhy' : 'data.end.what', {
                login: goes.login,
              })}
            </p>
            {#if kind === 'still-served'}
              <p>{t('data.end.sites')}</p>
            {/if}
            {#if kind !== 'left'}
              {#if mail && goes.email !== undefined}
                <p>{t('data.end.mail', { email: goes.email })}</p>
              {/if}
              <p>
                {t('data.end.tools')}
                <a href={HOME_PATH}>{t('data.end.home')}</a>
              </p>
            {:else}
              <p><a href={LOGIN_PATH}>{t('data.end.signIn')}</a></p>
            {/if}
          </Step>
        {/if}
      {/snippet}
    </DeskFrame>
  {/if}
  {#if !ended}
    <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
  {/if}
</section>

<style>
  .part {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
  }

  h2,
  p {
    margin: 0;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p {
    max-width: var(--k-prose-measure);
  }

  ul {
    display: grid;
    gap: var(--k-space-2);
    margin: 0;
    padding-left: var(--k-space-6);
    max-width: var(--k-prose-measure);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
