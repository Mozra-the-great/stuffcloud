import { getContext, setContext } from 'svelte';
import type { Router } from './router/router.svelte.ts';
import type { ToolEntry } from './tools.ts';

const TOOLS = Symbol('stuffcloud.tools');

/** Makes the tool list available to the shell's pages and the search (read it with `getTools`). */
export function provideTools(tools: () => readonly ToolEntry[]): void {
  setContext(TOOLS, tools);
}

export function getTools(): readonly ToolEntry[] {
  const tools = getContext<(() => readonly ToolEntry[]) | undefined>(TOOLS);
  if (tools === undefined) {
    throw new Error('getTools() needs a parent that called provideTools()');
  }
  return tools();
}

const NAVIGATE = Symbol('stuffcloud.navigate');

/** Goes to an address of the app, as `Router.navigate` does. */
export type Navigate = (to: string, options?: { readonly replace?: boolean }) => void;

/** Lets a page go somewhere by itself, after a sign-in for example (read it with `getNavigate`). */
export function provideNavigate(router: () => Router): void {
  setContext<Navigate>(NAVIGATE, (to, options) => {
    router().navigate(to, options);
  });
}

export function getNavigate(): Navigate {
  const navigate = getContext<Navigate | undefined>(NAVIGATE);
  if (navigate === undefined) {
    throw new Error('getNavigate() needs a parent that called provideNavigate()');
  }
  return navigate;
}
