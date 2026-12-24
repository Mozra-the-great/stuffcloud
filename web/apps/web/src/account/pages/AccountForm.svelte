<script lang="ts">
  import { Button } from '@mozra-the-great/kern';
  import { tick, type Snippet } from 'svelte';
  import { focusField, keepingFocus } from '../focus.ts';

  /** A form of the account pages: one submit at a time, and the focus where the visitor goes on. */
  interface Props {
    /** Name of the form: the id of a heading. */
    labelledby: string;
    submit: string;
    working: string;
    /** A second button that sends the same form to another end (a preview). */
    other?: string | undefined;
    /** Whether it takes something away; the button says so. */
    danger?: boolean;
    /** Checks what was typed before anything is sent; the name of the first field to correct. */
    check: () => string | undefined;
    /** Sends it (`other`: with the second button); the name of the field to go on in, when the server did not take one. */
    send: (other: boolean) => Promise<string | undefined>;
    children: Snippet;
  }

  let {
    labelledby,
    submit,
    working,
    other,
    danger = false,
    check,
    send,
    children,
  }: Props = $props();

  let form: HTMLFormElement | undefined = $state();
  let busy = $state(false);
  /** Which button was pressed last; Enter in a field presses the first one. */
  let viaOther = $state(false);

  function goTo(name: string | undefined): void {
    if (name !== undefined) {
      focusField(form, name);
    }
  }

  async function handle(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (busy) {
      return;
    }
    const missing = check();
    if (missing !== undefined) {
      goTo(missing);
      return;
    }
    busy = true;
    goTo(
      await keepingFocus(async () => {
        const wrong = await send(viaOther);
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
    <Button
      type="submit"
      variant={danger ? 'danger' : 'primary'}
      loading={busy && !viaOther}
      disabled={busy && viaOther}
      loadingLabel={working}
      onclick={() => {
        viaOther = false;
      }}
    >
      {submit}
    </Button>
    {#if other !== undefined}
      <Button
        type="submit"
        variant="secondary"
        loading={busy && viaOther}
        disabled={busy && !viaOther}
        loadingLabel={working}
        onclick={() => {
          viaOther = true;
        }}
      >
        {other}
      </Button>
    {/if}
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
    max-width: var(--k-width-form);
  }

  div {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
