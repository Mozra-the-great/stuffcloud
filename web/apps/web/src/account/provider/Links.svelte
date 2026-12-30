<script lang="ts">
  import { Button } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/provider.ts';
  import Ask from '../desk/Ask.svelte';
  import { Desk } from '../desk/desk.svelte.ts';
  import DeskFrame from '../desk/DeskFrame.svelte';
  import type { Stop } from '../desk/lists.ts';
  import Step from '../desk/Step.svelte';
  import { failureText } from '../failure.ts';
  import { readFeatures, readProfile } from '../offers.ts';
  import { ACCOUNT_PATH, LINKS_PATH, loginPath } from '../paths.ts';
  import StepUp from '../second-factor/StepUp.svelte';
  import { sharedSession, type SessionStore } from '../session.ts';
  import { readLinks, unlink, type Link } from './links.ts';
  import { beginLink } from './provider.ts';
  import { keepTrip } from './trip.ts';

  /** The own account and the provider of single sign-on (#36): linking and unlinking. */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Phase =
    | 'list'
    | { readonly kind: 'ask'; readonly link: Link }
    /** The session is confirmed first; then it goes on with `again`. */
    | { readonly kind: 'step-up'; readonly again: () => Promise<void> };

  const navigate = getNavigate();
  let status = $state<'checking' | 'silent' | 'refused' | 'ready'>('checking');
  let login = $state('');
  /** What the provider is called; `undefined` when the server has none now. */
  let provider = $state<string | undefined>();
  /** An admin has restricted the account to the provider (ADR 0081). */
  let restricted = $state(false);
  let phase = $state.raw<Phase>('list');
  let open = true;
  /** Asked again after every answer: the visitor may have left meanwhile. */
  const closed = (): boolean => !open;

  const desk = new Desk<Link>(
    () => readLinks(session),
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
      return;
    }
    if (view.kind !== 'signed-in') {
      navigate(loginPath(LINKS_PATH), { replace: true });
      return;
    }
    const [features, profile] = await Promise.all([readFeatures(session), readProfile(session)]);
    if (closed()) {
      return;
    }
    login = view.login;
    provider = features?.provider;
    restricted = profile?.provider_only === true;
    phase = 'list';
    status = features === undefined ? 'silent' : 'ready';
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

  /** A write that changed nothing, as far as the page knows; back to the list. */
  async function stopped(
    stop: Stop,
    again: () => Promise<void>,
    ...more: Parameters<typeof desk.stop> extends [Stop, ...infer Rest] ? Rest : never
  ): Promise<void> {
    if (stop.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again };
      return;
    }
    await desk.stop(stop, ...more);
    if (phase !== 'list') {
      await show('list');
    }
  }

  /** Goes to the provider; `/login/oidc` finishes it and comes back here. */
  async function link(): Promise<void> {
    desk.clear();
    const answer = await beginLink(session);
    if (closed()) {
      return;
    }
    if (answer.kind === 'leave') {
      if (keepTrip({ purpose: 'link', next: LINKS_PATH })) {
        navigate(answer.address);
        return;
      }
      desk.notice = () => t('link.noStorage');
      await show('list');
    } else if (answer.kind === 'provider-off' || answer.kind === 'provider-silent') {
      const { kind } = answer;
      desk.notice = () => t(kind === 'provider-off' ? 'provider.offHere' : 'provider.silentHere');
      await show('list');
    } else {
      await stopped(answer, link, { conflict: () => t('link.already') });
    }
  }

  async function remove(entry: Link): Promise<void> {
    desk.clear();
    const answer = await unlink(session, entry);
    if (closed()) {
      return;
    }
    if (answer.kind === 'unlinked') {
      desk.result = () => t('link.removed');
      await desk.load();
      await show('list');
    } else if (answer.kind === 'last-way') {
      desk.notice = () => t(restricted ? 'link.lastOnlyWay' : 'link.lastWay');
      await show('list');
    } else {
      await stopped(
        answer,
        () => remove(entry),
        {},
        (_before, now) => () =>
          t(now.some(({ id }) => id === entry.id) ? 'link.notRemoved' : 'link.removed'),
      );
    }
  }

  const moment = (time: Date): string =>
    i18n.date(time, { dateStyle: 'medium', timeStyle: 'short' });

  function dates({ added, used }: Link): string {
    return [
      ...(added === undefined ? [] : [t('link.added', { date: moment(added) })]),
      used === undefined ? t('link.notUsed') : t('link.used', { date: moment(used) }),
    ].join(' ');
  }
</script>

{#if status === 'silent'}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={status === 'checking'}>
    <h1 class="page-title">{t('link.title')}</h1>
    {#if status === 'ready'}
      <p>{t(restricted ? 'link.onlyWay' : 'link.about')}</p>
      <DeskFrame {desk}>
        {#snippet children(items: readonly Link[])}
          {#if phase === 'list'}
            <Step {desk} title={t('link.list')}>
              {#if items.length === 0}
                <p>{t('link.none')}</p>
              {:else}
                <ul>
                  {#each items as entry (entry.id)}
                    <li>
                      <strong>{entry.issuer}</strong>
                      <span>{t(entry.usable ? 'link.usable' : 'link.unusable')}</span>
                      <span class="dates">{dates(entry)}</span>
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={desk.working}
                        aria-label={t('link.removeOne', { issuer: entry.issuer })}
                        onclick={() => {
                          desk.clear();
                          void show({ kind: 'ask', link: entry });
                        }}
                      >
                        {t('link.remove')}
                      </Button>
                    </li>
                  {/each}
                </ul>
              {/if}
              {#if provider === undefined}
                <p>{t('provider.offHere')}</p>
              {:else if !items.some(({ usable }) => usable)}
                <p>{t('link.addWhat')}</p>
                <div>
                  <Button
                    loading={desk.working}
                    loadingLabel={t('login.toProvider')}
                    onclick={() => void desk.run(link)}
                  >
                    {t('link.add', { name: provider })}
                  </Button>
                </div>
              {/if}
            </Step>
          {:else if phase.kind === 'ask'}
            {@const { link: entry } = phase}
            <Ask
              {desk}
              title={t('link.ask', { issuer: entry.issuer })}
              what={t('link.askWhat')}
              action={t('link.remove')}
              onconfirm={() => remove(entry)}
              oncancel={() => void show('list')}
            />
          {:else}
            {@const { again } = phase}
            <StepUp
              {session}
              {login}
              notify={(text: (() => string) | undefined) => {
                desk.notice = text;
              }}
              onconfirmed={again}
              onsignedout={check}
              oncancel={() => {
                desk.clear();
                void show('list');
              }}
            />
          {/if}
        {/snippet}
      </DeskFrame>
    {:else}
      <p role={status === 'refused' ? 'alert' : undefined}>
        {status === 'refused' ? failureText({ kind: 'refused' }) : t('link.checking')}
      </p>
    {/if}
    <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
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

  .dates {
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
