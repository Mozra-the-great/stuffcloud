<script lang="ts">
  import { Button } from '@mozra-the-great/kern';
  import { tick, type Snippet } from 'svelte';
  import { keepingFocus } from '../focus.ts';

  /** A form of the account pages: one submit at a time, and the focus where the visitor goes on. */
  interface Props {
    /** Name of the form: the id of a heading. */
    labelledby: string;
    submit: string;
    working: string;
    /** Checks what was typed before anything is sent; the name of the first field to correct. */
    check: () => string | undefined;
    /** Sends it; the name of the field to go on in, when the server did not take one. */
    send: () => Promise<string | undefined>;
    children: Snippet;
  }

  let { labelledby, submit, working, check, send, children }: Props = $props();

  let form: HTMLFormElement | undefined = $state();
  let busy = $state(false);

  function focusField(name: string | undefined): void {
    if (name !== undefined) {
      form?.querySelector<HTMLInputElement>(`input[name="${name}"]`)?.focus();
    }
  }

  async function handle(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (busy) {
      return;
    }
    const missing = check();
    if (missing !== undefined) {
      focusField(missing);
      return;
    }
    busy = true;
    focusField(
      await keepingFocus(async () => {
        const wrong = await send();
        busy = false;
        await tick();
        return wrong;
      }),
    );
  }
</script>

<!-- `method="post"`: should the handler ever be missing, the browser must not put a password in the address. -->
<form
  method="post"
  novalidate
  aria-labelledby={labelledby}
  bind:this={form}
  onsubmit={(event) => void handle(event)}
>
  {@render children()}
  <div>
    <Button type="submit" loading={busy} loadingLabel={working}>{submit}</Button>
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
    max-width: var(--sc-form-width);
  }
</style>
