<script lang="ts">
  import { Checkbox, Input, Mascot, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import ErrorState from '../../app/ErrorState.svelte';
  import { MASCOT_URLS } from '../../app/mascots.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/account.ts';
  import { requestReset, resetPassword } from '../changes.ts';
  import { failureText } from '../failure.ts';
  import { takeSecret } from '../fragment.ts';
  import { firstWrong, newPasswordErrors, type FieldErrors } from '../new-password.ts';
  import { readFeatures } from '../offers.ts';
  import { LOGIN_PATH } from '../paths.ts';
  import { sharedSession, type Failure, type SessionStore } from '../session.ts';
  import AccountForm from './AccountForm.svelte';
  import NewPassword from './NewPassword.svelte';

  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  type Notice = 'broken' | 'used' | 'uncertain' | Failure;

  const navigate = getNavigate();
  const uid = $props.id();
  const headingId = `${uid}-heading`;
  // In memory only: `takeSecret` has removed it from the address.
  let secret = $state.raw<string | undefined>();
  let mail = $state<boolean | undefined>();
  let minimum = $state<number | undefined>();
  let unreachable = $state(false);
  let accepted = $state(false);
  let notice = $state.raw<Notice | undefined>();
  let name = $state('');
  let nameMissing = $state(false);
  let password = $state('');
  let repeated = $state('');
  let endEditLinks = $state(false);
  let errors = $state.raw<FieldErrors>({});
  let acceptedHeading: HTMLElement | undefined = $state();
  let open = true;

  const message = $derived(notice === undefined ? '' : textOf(notice));

  function textOf(reason: Notice): string {
    switch (reason) {
      case 'broken':
        return t('reset.linkBroken');
      case 'used':
        return t('reset.linkUsed');
      case 'uncertain':
        return t('reset.uncertain');
      default:
        return failureText(reason);
    }
  }

  function readLink(): void {
    const link = takeSecret('token');
    if (link.kind !== 'none') {
      secret = link.kind === 'secret' ? link.value : undefined;
      notice = link.kind === 'broken' ? 'broken' : undefined;
      accepted = false;
    }
  }
  // Before anything else of the page runs, so that the address has it for as short as possible.
  readLink();

  /** Without a link the page needs the answer; with one it only names the shortest password. */
  async function check(): Promise<void> {
    unreachable = false;
    const now = await readFeatures(session);
    if (open) {
      mail = now?.mail;
      minimum = now?.passwordMinLength;
      unreachable = now === undefined;
    }
  }

  onMount(() => {
    void check();
    return (): void => {
      open = false;
    };
  });

  function edited(field: string): void {
    errors = { ...errors, [field]: undefined };
  }

  function checkName(): string | undefined {
    nameMissing = name.trim() === '';
    return nameMissing ? 'username' : undefined;
  }

  async function ask(): Promise<undefined> {
    notice = undefined;
    const result = await requestReset(session, name.trim(), i18n.locale);
    if (result.kind === 'accepted') {
      accepted = true;
      await tick();
      acceptedHeading?.focus();
    } else if (result.kind === 'no-mail') {
      mail = false;
    } else {
      notice = result;
    }
  }

  function checkPassword(): string | undefined {
    errors = newPasswordErrors({ password, repeated });
    return firstWrong(['new-password', 'repeat-password'], errors);
  }

  async function reset(): Promise<string | undefined> {
    notice = undefined;
    const links = endEditLinks;
    const result = await resetPassword(session, String(secret), password, links);
    if (result.kind === 'done') {
      // Said even when the visitor has left the page: it happened.
      toast.ok(t('reset.done', { links: t(links ? 'reset.linksEnded' : 'reset.linksStay') }), {
        duration: 0,
      });
      if (open) {
        navigate(LOGIN_PATH, { replace: true });
      }
      return undefined;
    }
    if (result.kind === 'unreachable') {
      notice = 'uncertain';
    } else if (result.kind !== 'fields') {
      notice = result;
    } else if (result.fields.has('token')) {
      secret = undefined;
      notice = 'used';
      if (mail === undefined) {
        await check();
      }
    } else if (result.fields.has('password')) {
      errors = { 'new-password': 'password.newInvalid' };
      password = '';
      repeated = '';
      return 'new-password';
    } else {
      notice = { kind: 'refused' };
    }
    return undefined;
  }
</script>

<!-- Another reset link opened in this tab changes the fragment only: the page is not loaded again. -->
<svelte:window onhashchange={readLink} />

{#if unreachable && secret === undefined}
  <ErrorState offline={!navigator.onLine} onretry={() => void check()} />
{:else}
  <section class="page" aria-busy={secret === undefined && mail === undefined}>
    <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
    <h1 class="page-title" id={headingId}>{t('reset.title')}</h1>
    {#if secret !== undefined}
      <p>{t('reset.effect')}</p>
      <AccountForm
        labelledby={headingId}
        submit={t('password.submit')}
        working={t('password.working')}
        check={checkPassword}
        send={reset}
      >
        <NewPassword {minimum} bind:password bind:repeated {errors} onedit={edited} />
        <!-- How many there are is not said: whoever has only the link is not known to be the owner yet. -->
        <Checkbox
          label={t('reset.linksToo')}
          hint={t('account.linksHint')}
          name="end-edit-links"
          bind:checked={endEditLinks}
        />
      </AccountForm>
    {:else if accepted}
      <h2 tabindex="-1" bind:this={acceptedHeading}>{t('reset.accepted')}</h2>
      <p>{t('reset.acceptedText')}</p>
      <p>{t('reset.noMail')}</p>
    {:else if mail === true}
      <p>{t('reset.intro')}</p>
      <AccountForm
        labelledby={headingId}
        submit={t('reset.ask')}
        working={t('reset.asking')}
        check={checkName}
        send={ask}
      >
        <Input
          label={t('login.name')}
          name="username"
          autocomplete="username"
          autocapitalize="none"
          spellcheck={false}
          error={nameMissing ? t('login.nameMissing') : ''}
          oninput={() => {
            nameMissing = false;
          }}
          bind:value={name}
        />
      </AccountForm>
    {:else if mail === false}
      <p>{t('reset.askAdmin')}</p>
    {:else}
      <p>{t('reset.checking')}</p>
    {/if}
    <StatusMessage kind="alert" {message} />
    <p><a href={LOGIN_PATH}>{t('reset.toLogin')}</a></p>
  </section>
{/if}

<style>
  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  p a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
