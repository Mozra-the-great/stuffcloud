<script lang="ts">
  import { Button } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/sessions.ts';
  import Ask from '../desk/Ask.svelte';
  import { Desk } from '../desk/desk.svelte.ts';
  import DeskFrame from '../desk/DeskFrame.svelte';
  import Step from '../desk/Step.svelte';
  import { failureText } from '../failure.ts';
  import { ACCOUNT_PATH, loginPath, SESSIONS_PATH } from '../paths.ts';
  import StepUp from '../second-factor/StepUp.svelte';
  import { sharedSession, type SessionStore } from '../session.ts';
  import Everywhere from './Everywhere.svelte';
  import { endSession, readSessions, wayText, type SessionEntry } from './sessions.ts';

  /** The sessions of the own account (#512): seeing them and ending one. */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Phase =
    | 'list'
    | { readonly kind: 'ask'; readonly entry: SessionEntry }
    /** This session is confirmed first; then it goes on with `entry`. */
    | { readonly kind: 'step-up'; readonly entry: SessionEntry };

  const navigate = getNavigate();
  let status = $state<'checking' | 'silent' | 'refused' | 'ready'>('checking');
  let login = $state('');
  let phase = $state.raw<Phase>('list');
  let open = true;
  /** Asked again after every answer: the visitor may have left meanwhile. */
  const closed = (): boolean => !open;

  const desk = new Desk<SessionEntry>(
    () => readSessions(session),
    () => ({
      onsignedout: () => void check(),
      onforbidden: (): void => {
        status = 'refused';
      },
    }),
  );

  async function check(): Promise<void> {
    status = 'checking';
    const view = await session.read();
    if (closed()) {
      return;
    }
    if (view === undefined) {
      status = 'silent';
    } else if (view.kind === 'signed-in') {
      login = view.login;
      phase = 'list';
      status = 'ready';
    } else {
      navigate(loginPath(SESSIONS_PATH), { replace: true });
    }
  }

  onMount(() => {
    void check();
    return (): void => {
      open = false;
    };
  });

  async function show(next: Phase): Promise<void> {
    phase = next;
    await desk.arrive();
  }

  async function end(entry: SessionEntry): Promise<void> {
    desk.clear();
    const answer = await endSession(session, entry);
    if (closed()) {
      return;
    }
    if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', entry };
      return;
    }
    if (answer.kind === 'ended') {
      desk.result = () => t('sessions.ended');
      await desk.load();
    } else {
      await desk.stop(
        answer,
        { gone: () => t('sessions.gone') },
        (_before, now) => () =>
          t(now.some(({ id }) => id === entry.id) ? 'sessions.notEnded' : 'sessions.ended'),
      );
    }
    await show('list');
  }

  const moment = (time: Date): string =>
    i18n.date(time, { dateStyle: 'medium', timeStyle: 'short' });
</script>

{#if status === 'silent'}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={status === 'checking'}>
    <h1 class="page-title">{t('sessions.title')}</h1>
    {#if status === 'ready'}
      <p>{t('sessions.about')}</p>
      <DeskFrame {desk}>
        {#snippet children(items: readonly SessionEntry[])}
          {#if phase === 'list'}
            <Step {desk} title={t('sessions.list')}>
              <ul>
                {#each items as entry (entry.id)}
                  {@const way = wayText(entry)}
                  <li>
                    <strong>{t('sessions.began', { date: moment(entry.began) })}</strong>
                    {#if way !== undefined}
                      <span>{way}</span>
                    {/if}
                    <span class="used">{t('sessions.used', { date: moment(entry.used) })}</span>
                    {#if entry.current}
                      <span>{t('sessions.current')}</span>
                    {:else}
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={desk.working}
                        aria-label={t('sessions.endOne', { date: moment(entry.began) })}
                        onclick={() => {
                          desk.clear();
                          void show({ kind: 'ask', entry });
                        }}
                      >
                        {t('sessions.end')}
                      </Button>
                    {/if}
                  </li>
                {/each}
              </ul>
            </Step>
          {:else if phase.kind === 'ask'}
            {@const { entry } = phase}
            <Ask
              {desk}
              title={t('sessions.ask', { date: moment(entry.began) })}
              what={t('sessions.askWhat')}
              action={t('sessions.end')}
              onconfirm={() => end(entry)}
              oncancel={() => void show('list')}
            />
          {:else}
            {@const { entry } = phase}
            <StepUp
              {session}
              {login}
              notify={(text: (() => string) | undefined) => {
                desk.notice = text;
              }}
              onconfirmed={() => end(entry)}
              onsignedout={check}
              oncancel={() => {
                desk.clear();
                void show('list');
              }}
            />
          {/if}
        {/snippet}
      </DeskFrame>
      <!-- Also while the list is missing and next to the confirmation: whoever suspects a thief has this in any case. -->
      <Everywhere {session} />
    {:else}
      <p role={status === 'refused' ? 'alert' : undefined}>
        {status === 'refused' ? failureText({ kind: 'refused' }) : t('sessions.checking')}
      </p>
    {/if}
    <p><a href={ACCOUNT_PATH}>{t('sessions.back')}</a></p>
  </section>
{/if}

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--k-space-2);
    overflow-wrap: anywhere;
  }

  .used {
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
