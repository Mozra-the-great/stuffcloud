<script lang="ts">
  import { LiveAnnouncer, Toaster } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import Account from '../src/account/pages/Account.svelte';
  import Login from '../src/account/pages/Login.svelte';
  import Password from '../src/account/pages/Password.svelte';
  import PasswordReset from '../src/account/pages/PasswordReset.svelte';
  import Register from '../src/account/pages/Register.svelte';
  import Passkeys from '../src/account/passkeys/Passkeys.svelte';
  import Links from '../src/account/provider/Links.svelte';
  import ProviderReturn from '../src/account/provider/Return.svelte';
  import Data from '../src/account/data/Data.svelte';
  import SecondFactor from '../src/account/second-factor/SecondFactor.svelte';
  import Upload from '../src/account/upload/Upload.svelte';
  import Anonymous from '../src/account/anonymous/Anonymous.svelte';
  import Edit from '../src/account/texts/Edit.svelte';
  import Texts from '../src/account/texts/Texts.svelte';
  import Usage from '../src/account/usage/Usage.svelte';
  import Sessions from '../src/account/sessions/Sessions.svelte';
  import Tokens from '../src/account/tokens/Tokens.svelte';
  import Admin from '../src/admin/Admin.svelte';
  import type { SessionStore } from '../src/account/session.ts';
  import { provideNavigate, provideTools } from '../src/app/context.ts';
  import type { Router } from '../src/app/router/router.svelte.ts';
  import { ShownTools } from '../src/app/shown-tools.svelte.ts';
  import { TOOL_ENTRIES } from '../src/app/tool-entries.ts';

  /** An account page with a store of its own, and the parts of the shell it needs. */
  interface Props {
    page:
      | 'login'
      | 'provider'
      | 'links'
      | 'account'
      | 'register'
      | 'reset'
      | 'password'
      | 'factor'
      | 'passkeys'
      | 'tokens'
      | 'sessions'
      | 'data'
      | 'upload'
      | 'usage'
      | 'texts'
      | 'edit'
      | 'anonymous'
      | 'admin';
    session: SessionStore;
    router: Router;
    query?: string;
    /** The last segment of the address of an admin page. */
    admin?: string | undefined;
    tools?: ShownTools;
  }

  let {
    page,
    session,
    router,
    query = '',
    admin,
    tools = new ShownTools(TOOL_ENTRIES),
  }: Props = $props();
  provideNavigate(() => untrack(() => router));
  provideTools(() => untrack(() => tools));
</script>

<LiveAnnouncer />
<main>
  {#if page === 'login'}
    <Login {session} params={{}} query={new URLSearchParams(query)} />
  {:else if page === 'provider'}
    <ProviderReturn {session} />
  {:else if page === 'links'}
    <Links {session} />
  {:else if page === 'register'}
    <Register {session} />
  {:else if page === 'reset'}
    <PasswordReset {session} />
  {:else if page === 'password'}
    <Password {session} />
  {:else if page === 'factor'}
    <SecondFactor {session} params={{}} query={new URLSearchParams(query)} />
  {:else if page === 'passkeys'}
    <Passkeys {session} params={{}} query={new URLSearchParams(query)} />
  {:else if page === 'sessions'}
    <Sessions {session} />
  {:else if page === 'tokens'}
    <Tokens {session} />
  {:else if page === 'data'}
    <Data {session} />
  {:else if page === 'upload'}
    <Upload {session} />
  {:else if page === 'usage'}
    <Usage {session} />
  {:else if page === 'texts'}
    <Texts {session} />
  {:else if page === 'edit'}
    <Edit {session} />
  {:else if page === 'anonymous'}
    <Anonymous {session} />
  {:else if page === 'admin'}
    <Admin {session} params={admin === undefined ? {} : { page: admin }} />
  {:else}
    <Account {session} />
  {/if}
</main>
<Toaster label="Notifications" dismissLabel="Dismiss" />
