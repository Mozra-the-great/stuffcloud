<script lang="ts">
  import './styles/index.css';
  import { onMount } from 'svelte';
  import Shell from './app/Shell.svelte';
  import { buildRoutes } from './app/routes.ts';
  import { Router } from './app/router/router.svelte.ts';
  import { loadSeasonLayer } from './app/season.ts';
  import { ShownTools } from './app/shown-tools.svelte.ts';
  import { TOOL_ENTRIES } from './app/tool-entries.ts';

  const tools = new ShownTools(TOOL_ENTRIES);
  const router = new Router(buildRoutes(TOOL_ENTRIES, (id) => tools.shows(id)));

  // After the first drawing, which never waits for the answer (ADR 0038).
  onMount(() => {
    void import('./app/tool-switches.ts')
      .then(({ follow }) => follow(tools, window.location.origin))
      .then(() => {
        router.retry();
      })
      // The chunk did not arrive: the last answer holds.
      .catch(() => undefined);
  });
</script>

<Shell {router} {tools} season={loadSeasonLayer} />
