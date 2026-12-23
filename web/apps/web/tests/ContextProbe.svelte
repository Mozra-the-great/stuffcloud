<script lang="ts">
  import { getNavigate, getTools } from '../src/app/context.ts';

  let { read }: { read: 'tools' | 'navigate' } = $props();
  // svelte-ignore state_referenced_locally
  const found = read === 'tools' ? getTools().list.length : getNavigate().length;
</script>

<p>{found}</p>
