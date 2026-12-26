<script lang="ts">
  import { Button, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import { getNavigate } from '../../app/context.ts';
  import { t } from '../../i18n/pages/sessions.ts';
  import { keepingFocus } from '../focus.ts';
  import { LOGIN_PATH, TOKENS_PATH } from '../paths.ts';
  import type { SessionStore } from '../session.ts';

  /** Signing out everywhere, next to the list and to every question of its page: the way out that needs no confirmation. */
  let { session }: { session: SessionStore } = $props();

  const navigate = getNavigate();
  const uid = $props.id();
  let working = $state(false);
  let failure = $state<'unreachable' | 'refused' | undefined>();
  /** Whether a request got no answer: the server may have done it all the same. */
  let lost = false;
  let open = true;

  onMount(() => (): void => {
    open = false;
  });

  async function leave(): Promise<void> {
    failure = undefined;
    working = true;
    await keepingFocus(async () => {
      const result = await session.signOut('everywhere');
      if (result.kind === 'unreachable' || result.kind === 'refused') {
        failure = result.kind;
        lost ||= result.kind === 'unreachable';
        working = false;
        await tick();
        return;
      }
      if (result.kind === 'signed-out') {
        toast.ok(t('account.signedOutEverywhere', { count: result.ended ?? 0 }));
      } else if (result.kind === 'no-session') {
        toast.warn(t(lost ? 'account.noSessionOpen' : 'account.noSession'), { duration: 0 });
      }
      // Another account in this browser: the next page asks who is signed in, and says it.
      if (open) {
        navigate(LOGIN_PATH, { replace: true });
      }
    });
  }
</script>

<section aria-labelledby="{uid}-title">
  <h2 id="{uid}-title">{t('sessions.everywhere')}</h2>
  <p>{t('sessions.copied')}</p>
  <p id="{uid}-what">{t('sessions.everywhereWhat')}</p>
  <p><a href={TOKENS_PATH}>{t('account.manageTokens')}</a></p>
  <div>
    <Button
      variant="danger"
      aria-describedby="{uid}-what"
      loading={working}
      loadingLabel={t('account.signingOut')}
      onclick={() => void leave()}
    >
      {t('account.signOutEverywhere')}
    </Button>
  </div>
  <StatusMessage
    kind="alert"
    message={failure === undefined
      ? ''
      : t(failure === 'unreachable' ? 'account.signOutUnreachable' : 'account.signOutRefused')}
  />
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    width: 100%;
  }

  h2,
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  h2 {
    font-size: var(--k-text-lg);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
