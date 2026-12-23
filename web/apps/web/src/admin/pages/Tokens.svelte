<script lang="ts">
  import type { AdminPageProps } from '../pages.ts';
  import TokenDesk from '../TokenDesk.svelte';

  let props: AdminPageProps = $props();
</script>

<TokenDesk {...props} />
