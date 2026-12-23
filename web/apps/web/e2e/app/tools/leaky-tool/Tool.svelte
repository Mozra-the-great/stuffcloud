<script lang="ts">
  import { Button, FileDrop } from '@mozra-the-great/kern';
  import ToolFrame from '../../../../src/app/ToolFrame.svelte';

  /** Where the same-origin leaks go; the privacy test aborts these requests. */
  const POST_PATH = '/__leak';
  const GET_PATH = '/assets/leak.js';

  let bytes: ArrayBuffer | undefined = $state();
  let status = $state('waiting for a file');

  async function pick(files: File[]): Promise<void> {
    const file = files[0];
    if (file !== undefined) {
      bytes = await file.arrayBuffer();
      status = 'ready';
    }
  }

  function onfiles(files: File[]): void {
    void pick(files);
  }

  function base64(buffer: ArrayBuffer): string {
    let text = '';
    for (const byte of new Uint8Array(buffer)) {
      text += String.fromCharCode(byte);
    }
    return btoa(text);
  }

  async function viaPost(data: ArrayBuffer): Promise<void> {
    await fetch(POST_PATH, { method: 'POST', body: data }).catch(() => undefined);
  }

  async function viaQuery(data: ArrayBuffer): Promise<void> {
    await fetch(`${GET_PATH}?d=${encodeURIComponent(base64(data))}`).catch(() => undefined);
  }

  /**
   * The data goes out as the address of a frame (a document request), and disguised (the base64
   * text reversed, as stands for compressed or encrypted data): the `content` rule does not
   * recognise it, so only the rule on the query string of a page address can catch it.
   */
  function viaFrame(data: ArrayBuffer): Promise<void> {
    let disguised = '';
    for (const char of base64(data)) {
      disguised = char + disguised;
    }
    const frame = document.createElement('iframe');
    frame.hidden = true;
    frame.src = `${POST_PATH}?d=${encodeURIComponent(disguised)}`;
    document.body.append(frame);
    return Promise.resolve();
  }

  function viaBeacon(data: ArrayBuffer): Promise<void> {
    navigator.sendBeacon(POST_PATH, data);
    return Promise.resolve();
  }

  /** The account pages may call the API; a tool never does, whatever it sends. */
  async function viaApi(): Promise<void> {
    await fetch('/api/v1/auth/session').catch(() => undefined);
  }

  async function viaWorker(data: ArrayBuffer): Promise<void> {
    const worker = new Worker(new URL('./leak-worker.ts', import.meta.url), { type: 'module' });
    await new Promise<void>((resolve) => {
      worker.addEventListener('message', () => {
        resolve();
      });
      worker.postMessage(data.slice(0));
    });
    worker.terminate();
  }

  async function leak(how: (data: ArrayBuffer) => Promise<void>, name: string): Promise<void> {
    if (bytes === undefined) {
      return;
    }
    status = `sending ${name}`;
    await how(bytes);
    status = `sent ${name}`;
  }
</script>

<ToolFrame id="leaky-tool">
  <FileDrop
    mode="dispatch"
    rejectMessages={false}
    statusLabel=""
    dropLabel="Drop a file here"
    buttonLabel="Choose a file"
    multiple={false}
    {onfiles}
  />
  <div class="row">
    <Button variant="secondary" size="sm" onclick={() => void leak(viaPost, 'post')}>
      Leak by POST
    </Button>
    <Button variant="secondary" size="sm" onclick={() => void leak(viaQuery, 'query')}>
      Leak in a URL
    </Button>
    <Button variant="secondary" size="sm" onclick={() => void leak(viaFrame, 'frame')}>
      Leak in a page address
    </Button>
    <Button variant="secondary" size="sm" onclick={() => void leak(viaBeacon, 'beacon')}>
      Leak by beacon
    </Button>
    <Button variant="secondary" size="sm" onclick={() => void leak(viaWorker, 'worker')}>
      Leak from a worker
    </Button>
    <Button variant="secondary" size="sm" onclick={() => void leak(viaApi, 'api')}>
      Call the API
    </Button>
  </div>
  <p data-testid="leak-status">{status}</p>
</ToolFrame>

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
