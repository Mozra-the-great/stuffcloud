<script lang="ts">
  import { Button, Table, toast } from '@mozra-the-great/kern';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t, type TextsKey } from '../../i18n/pages/texts.ts';
  import Ask from '../desk/Ask.svelte';
  import { Desk } from '../desk/desk.svelte.ts';
  import DeskFrame from '../desk/DeskFrame.svelte';
  import type { ListResult } from '../desk/lists.ts';
  import Once from '../desk/Once.svelte';
  import Step from '../desk/Step.svelte';
  import { failureText } from '../failure.ts';
  import { ACCOUNT_PATH, loginPath, TEXTS_PATH } from '../paths.ts';
  import { sharedSession, type SessionStore } from '../session.ts';
  import type { SiteState } from '../usage/usage.ts';
  import { makeLink, readTexts, withdrawLink, type OwnText } from './texts.ts';

  /** The own texts, and who else can change them: whoever has the edit link (#51, ADR 0069). */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Phase =
    | { readonly kind: 'list' }
    | { readonly kind: 'ask'; readonly action: 'replace' | 'withdraw'; readonly text: OwnText }
    | { readonly kind: 'link'; readonly text: OwnText; readonly link: string };

  const STATE_TEXTS: Readonly<Record<SiteState, TextsKey>> = {
    draft: 'texts.state.draft',
    published: 'texts.state.published',
    expired: 'texts.state.expired',
    unpublished: 'texts.state.unpublished',
  };

  const navigate = getNavigate();
  let phase = $state.raw<Phase>({ kind: 'list' });
  let forbidden = $state(false);

  async function read(): Promise<ListResult<OwnText>> {
    const view = await session.read();
    if (view === undefined) {
      return { kind: 'unreachable' };
    }
    return view.kind === 'signed-in' ? readTexts(session) : { kind: 'signed-out' };
  }

  const desk = new Desk<OwnText>(read, () => ({
    onsignedout: () => {
      navigate(loginPath(TEXTS_PATH), { replace: true });
    },
    onforbidden: () => {
      forbidden = true;
    },
  }));

  async function show(next: Phase): Promise<void> {
    phase = next;
    await desk.arrive();
  }

  async function backToList(): Promise<void> {
    if (phase.kind !== 'list') {
      await show({ kind: 'list' });
    }
  }

  const sinceNow = (now: readonly OwnText[], text: OwnText): number | undefined =>
    now.find(({ address }) => address === text.address)?.since?.getTime();

  async function make(text: OwnText): Promise<void> {
    desk.clear();
    const answer = await makeLink(session, text);
    if (answer.kind === 'done') {
      if (desk.closed()) {
        toast.warn(t('once.left'), { duration: 0 });
        return;
      }
      await show({ kind: 'link', text, link: answer.link });
      return;
    }
    if (desk.closed()) {
      return;
    }
    await desk.stop(
      answer,
      {},
      (_before, now) => () =>
        t(sinceNow(now, text) === text.since?.getTime() ? 'list.notDone' : 'texts.lostLink'),
    );
    await backToList();
  }

  async function withdraw(text: OwnText): Promise<void> {
    desk.clear();
    const answer = await withdrawLink(session, text);
    if (desk.closed()) {
      return;
    }
    const { address } = text;
    if (answer.kind === 'done') {
      const { pending } = answer;
      desk.result = () => t(pending ? 'texts.withdrawnPending' : 'texts.withdrawn', { address });
      await desk.load();
    } else {
      await desk.stop(
        answer,
        {},
        (_before, now) => () =>
          sinceNow(now, text) === undefined ? t('texts.withdrawn', { address }) : t('list.notDone'),
      );
    }
    await backToList();
  }
</script>

<section class="page">
  <h1 class="page-title">{t('texts.title')}</h1>
  {#if forbidden}
    <p role="alert">{failureText({ kind: 'refused' })}</p>
  {:else}
    <p>{t('texts.about')}</p>
    <DeskFrame {desk}>
      {#snippet children(items: readonly OwnText[])}
        {#if phase.kind === 'list'}
          <Step {desk} title={t('texts.list')}>
            <Table
              stack
              caption={t('texts.list')}
              captionHidden
              empty={t('texts.none')}
              columns={[
                { key: 'address', label: t('texts.address'), rowHeader: true },
                { key: 'title', label: t('texts.name') },
                { key: 'state', label: t('texts.state') },
                { key: 'link', label: t('texts.link') },
                { key: 'text', label: t('list.actions'), labelHidden: true },
              ]}
              rows={items.map((text) => ({
                address: text.address,
                title: text.title === '' ? t('texts.untitled') : text.title,
                state: t(STATE_TEXTS[text.state]),
                link:
                  text.since === undefined
                    ? t('texts.noLink')
                    : t('texts.since', {
                        time: i18n.date(text.since, { dateStyle: 'medium', timeStyle: 'short' }),
                      }),
                text,
              }))}
            >
              {#snippet cell({ row, column, value })}
                {#if column.key === 'text'}
                  {@const text: OwnText = row.text}
                  <div class="actions">
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={desk.working}
                      aria-label={t(
                        text.since === undefined ? 'texts.makeOne' : 'texts.replaceOne',
                        { address: text.address },
                      )}
                      onclick={() => {
                        if (text.since === undefined) {
                          void desk.run(() => make(text));
                        } else {
                          desk.clear();
                          void show({ kind: 'ask', action: 'replace', text });
                        }
                      }}
                    >
                      {t(text.since === undefined ? 'texts.make' : 'texts.replace')}
                    </Button>
                    {#if text.since !== undefined}
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={desk.working}
                        aria-label={t('texts.withdrawOne', { address: text.address })}
                        onclick={() => {
                          desk.clear();
                          void show({ kind: 'ask', action: 'withdraw', text });
                        }}
                      >
                        {t('texts.withdraw')}
                      </Button>
                    {/if}
                  </div>
                {:else}
                  {value}
                {/if}
              {/snippet}
            </Table>
          </Step>
        {:else if phase.kind === 'ask'}
          {@const { action, text } = phase}
          <Ask
            {desk}
            title={t(action === 'replace' ? 'texts.askReplace' : 'texts.askWithdraw', {
              address: text.address,
            })}
            what={t(action === 'replace' ? 'texts.replaceWhat' : 'texts.withdrawWhat')}
            action={t(action === 'replace' ? 'texts.replace' : 'texts.withdraw')}
            onconfirm={() => (action === 'replace' ? make(text) : withdraw(text))}
            oncancel={() => void show({ kind: 'list' })}
          />
        {:else}
          <Once
            {desk}
            title={t('texts.ready', { address: phase.text.address })}
            what={t('texts.readyWhat')}
            value={phase.link}
            copy={t('once.copyLink')}
            name={t('once.link')}
            ondone={() => {
              // The list does not know the new link yet, so the rows are locked until it is read again: a first link would be replaced unasked.
              void desk.run(async () => {
                await show({ kind: 'list' });
                await desk.load();
              });
            }}
          />
        {/if}
      {/snippet}
    </DeskFrame>
  {/if}
  <p><a href={ACCOUNT_PATH}>{t('password.back')}</a></p>
</section>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-2);
  }
</style>
