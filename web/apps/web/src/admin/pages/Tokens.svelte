<script lang="ts">
  import TokenDesk from '../../account/tokens/TokenDesk.svelte';
  import type { AdminPageProps } from '../pages.ts';
  import { accountTokens } from '../tokens.ts';

  let { session, login, onsignedout, onforbidden }: AdminPageProps = $props();
</script>

<TokenDesk {session} {login} {onsignedout} {onforbidden} api={accountTokens()} />
