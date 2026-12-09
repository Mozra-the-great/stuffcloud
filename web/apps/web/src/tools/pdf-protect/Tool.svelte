<script lang="ts">
  import {
    Button,
    Checkbox,
    FileDrop,
    Input,
    Progress,
    RadioGroup,
    Select,
  } from '@mozra-the-great/kern';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type MessageKey } from '../../i18n/tools/pdf-protect.ts';
  import { CANCEL, focusFirst, PICK, START } from '../../pdf/focus.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { failureText, isAbort } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import {
    inspectProtection,
    prepareEngine,
    protectFile,
    unlockFile,
    type ProtectRunner,
  } from './client.ts';
  import { optionsProblemText, protectIssueText } from './issues.ts';
  import { protectedName, unlockedName } from './names.ts';
  import {
    ALL_ALLOWED,
    MAX_PASSWORD_BYTES,
    optionsProblem,
    passwordProblem,
    type OptionsProblem,
  } from './options.ts';
  import { createProtectPool } from './pool.ts';
  import type { Permissions, PrintRight, Protection, ProtectIssue } from './types.ts';

  type Mode = 'add' | 'remove';

  /** Why the chosen mode has nothing to do for a file that has `protection`. */
  function issueFor(chosen: Mode, found: Protection | undefined): ProtectIssue | undefined {
    if (found === undefined) {
      return undefined;
    }
    if (chosen === 'add') {
      return found === 'plain' ? undefined : 'already-protected';
    }
    return found === 'plain' ? 'not-protected' : undefined;
  }

  const OPENED: Readonly<Record<Protection, MessageKey>> = {
    plain: 'pdfprot.opened.plain',
    password: 'pdfprot.opened.password',
    restricted: 'pdfprot.opened.restricted',
  };

  interface Result {
    readonly url: string;
    readonly name: string;
    readonly size: number;
  }

  let runner: ProtectRunner | undefined;
  let controller: AbortController | undefined;
  /** Counts the files the visitor chose, so the answer for an earlier one is ignored. */
  let opened = 0;

  let engine = $state<'loading' | 'ready' | 'failed'>('loading');
  let engineShare = $state(0);
  let file = $state.raw<File | undefined>();
  let protection = $state<Protection | undefined>();
  let mode = $state<Mode>('add');
  let openPassword = $state('');
  let openRepeat = $state('');
  let ownerPassword = $state('');
  let ownerRepeat = $state('');
  let removePassword = $state('');
  let showPasswords = $state(false);
  let print = $state<PrintRight>('full');
  let copy = $state(true);
  let edit = $state(true);
  let annotate = $state(true);
  let assemble = $state(true);
  let working = $state(false);
  let completed = $state(0);
  let total = $state(1);
  let result = $state.raw<Result | undefined>();
  let status = $state('');
  let error = $state('');

  const hasOwner = $derived(ownerPassword !== '');
  const permissions = $derived<Permissions>(
    hasOwner ? { print, copy, edit, annotate, assemble } : ALL_ALLOWED,
  );
  const addProblem = $derived<OptionsProblem | undefined>(
    optionsProblem({ openPassword, ownerPassword, permissions }),
  );
  // An entry that is still the beginning of the password is not wrong yet: the error (an alert for a
  // screen reader) comes only when the repeat cannot become the password any more.
  const openMismatch = $derived(openRepeat !== '' && !openPassword.startsWith(openRepeat));
  const ownerMismatch = $derived(ownerRepeat !== '' && !ownerPassword.startsWith(ownerRepeat));
  const repeatsMatch = $derived(openRepeat === openPassword && ownerRepeat === ownerPassword);
  const modeIssue = $derived(issueFor(mode, protection));
  const needsRepeat = $derived(
    addProblem === undefined && !openMismatch && !ownerMismatch && !repeatsMatch,
  );
  const canStart = $derived(
    file !== undefined &&
      protection !== undefined &&
      modeIssue === undefined &&
      !working &&
      (mode === 'add'
        ? addProblem === undefined && repeatsMatch
        : protection === 'restricted' || removePassword !== ''),
  );
  const passwordType = $derived(showPasswords ? 'text' : 'password');
  const sharePercent = $derived(Math.round(engineShare * 100));

  const modeOptions = $derived([
    { value: 'add', label: t('pdfprot.mode.add') },
    { value: 'remove', label: t('pdfprot.mode.remove') },
  ]);
  const printOptions = $derived([
    { value: 'full', label: t('pdfprot.print.full') },
    { value: 'low', label: t('pdfprot.print.low') },
    { value: 'none', label: t('pdfprot.print.none') },
  ]);

  $effect(() => {
    runner = createProtectPool();
    void loadEngine(true);
    return () => {
      controller?.abort();
      forgetResult();
      runner?.terminate();
      runner = undefined;
    };
  });

  function pool(): ProtectRunner {
    if (runner === undefined) {
      throw new Error('the tool has no worker pool');
    }
    return runner;
  }

  /** Fetches the engine into the worker; `announce` says it in the status line (not after a cancel, which has its own word). */
  async function loadEngine(announce: boolean): Promise<void> {
    engine = 'loading';
    engineShare = 0;
    if (announce) {
      status = t('pdfprot.engine.loading');
    }
    try {
      const output = await prepareEngine(pool(), {
        onProgress: (done, steps) => {
          engineShare = done / steps;
        },
      });
      if (output.ok) {
        engine = 'ready';
        // Only while the page has nothing else to say: once a file was chosen, the status line is about the file.
        if (announce && file === undefined) {
          status = t('pdfprot.engine.ready');
        }
      } else {
        engine = 'failed';
        status = '';
        error = protectIssueText(output.issue, '');
      }
    } catch (failure: unknown) {
      if (isAbort(failure)) {
        return;
      }
      engine = 'failed';
      status = '';
      error = failureText();
    }
  }

  function forgetResult(): void {
    if (result !== undefined) {
      URL.revokeObjectURL(result.url);
      result = undefined;
    }
  }

  function forgetPasswords(): void {
    showPasswords = false;
    openPassword = '';
    openRepeat = '';
    ownerPassword = '';
    ownerRepeat = '';
    removePassword = '';
  }

  async function onfiles(files: File[]): Promise<void> {
    // The drop zone of this tool takes one file; if it ever gave more, the first one is used.
    const chosen = files[0];
    if (chosen === undefined) {
      return;
    }
    opened += 1;
    const mine = opened;
    forgetResult();
    forgetPasswords();
    error = '';
    file = chosen;
    protection = undefined;
    status = t('pdfprot.reading', { name: chosen.name });
    try {
      const output = await inspectProtection(pool(), chosen);
      if (mine !== opened) {
        return;
      }
      if (!output.ok) {
        file = undefined;
        status = '';
        error = protectIssueText(output.issue, chosen.name);
        return;
      }
      protection = output.protection;
      mode = output.protection === 'plain' ? 'add' : 'remove';
      status = t(OPENED[output.protection], { name: chosen.name });
    } catch (failure: unknown) {
      if (mine === opened && !isAbort(failure)) {
        file = undefined;
        status = '';
        error = failureText();
      }
    }
  }

  function onreject(files: File[]): void {
    error = t('pdf.drop.notPdf', { count: files.length });
  }

  function onmode(value: string): void {
    mode = value === 'remove' ? 'remove' : 'add';
    forgetResult();
    status = '';
    // What the file cannot do in this mode is said in the alert region, so a screen reader hears it.
    const issue = issueFor(mode, protection);
    error = issue === undefined || file === undefined ? '' : protectIssueText(issue, file.name);
  }

  async function start(): Promise<void> {
    const source = file;
    if (source === undefined || !canStart) {
      return;
    }
    const adding = mode === 'add';
    forgetResult();
    error = '';
    status = t(adding ? 'pdfprot.working.add' : 'pdfprot.working.remove');
    working = true;
    completed = 0;
    total = 1;
    controller = new AbortController();
    const { signal } = controller;
    void focusFirst(CANCEL);
    const call = {
      signal,
      onProgress: (done: number, steps: number): void => {
        completed = done;
        total = steps;
      },
    };
    try {
      const output = adding
        ? await protectFile(pool(), source, { openPassword, ownerPassword, permissions }, call)
        : await unlockFile(pool(), source, removePassword, call);
      if (!output.ok) {
        status = '';
        error = protectIssueText(output.issue, source.name);
        return;
      }
      const name = adding ? protectedName(source.name) : unlockedName(source.name);
      const blob = new Blob([output.bytes], { type: 'application/pdf' });
      result = { url: URL.createObjectURL(blob), name, size: blob.size };
      status = t(adding ? 'pdfprot.done.add' : 'pdfprot.done.remove', {
        name,
        size: formatBytes(blob.size, i18n.locale),
      });
      // The passwords are not kept in the page longer than the job needed them.
      forgetPasswords();
    } catch (failure: unknown) {
      if (isAbort(failure) || signal.aborted) {
        status = t('pdfprot.cancelled');
        // Cancelling stopped the worker and with it the engine; it is fetched again.
        void loadEngine(false);
      } else {
        status = '';
        error = failureText();
      }
    } finally {
      working = false;
      // The start button waits for new passwords when the job is done: the focus goes to choosing a file then.
      void focusFirst(START, PICK);
    }
  }

  function cancel(): void {
    controller?.abort();
  }

  function repeatError(mismatch: boolean): string {
    return mismatch ? t('pdfprot.problem.mismatch') : '';
  }

  function fieldError(value: string): string {
    return passwordProblem(value) === undefined
      ? ''
      : t('pdfprot.problem.invalid', { max: MAX_PASSWORD_BYTES });
  }
</script>

<ToolFrame id="pdf-protect">
  <FileDrop
    mode="dispatch"
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('pdf.drop.one')}
    buttonLabel={t('pdf.drop.oneButton')}
    accept=".pdf,application/pdf"
    multiple={false}
    disabled={working}
    onfiles={(files: File[]) => void onfiles(files)}
    {onreject}
  />

  {#if engine === 'loading'}
    <Progress
      label={t('pdfprot.engine.label')}
      value={sharePercent}
      max={100}
      valueText={t('pdfprot.engine.percent', { percent: sharePercent })}
    />
  {/if}

  {#if file !== undefined && protection !== undefined}
    <p class="file">
      <strong>{file.name}</strong>
      <span class="meta">{formatBytes(file.size, i18n.locale)}</span>
    </p>

    <RadioGroup
      inline
      label={t('pdfprot.mode')}
      options={modeOptions}
      value={mode}
      onchange={onmode}
    />

    <!-- A mode that has nothing to do for this file shows no form: the alert region below says why. -->
    {#if modeIssue === undefined && mode === 'add'}
      <div class="options">
        <Input
          keepHint
          label={t('pdfprot.openPassword')}
          hint={t('pdfprot.openPasswordHint')}
          error={fieldError(openPassword)}
          bind:value={openPassword}
          type={passwordType}
          autocomplete="new-password"
          autocapitalize="off"
          spellcheck={false}
        />
        <Input
          label={t('pdfprot.openRepeat')}
          error={repeatError(openMismatch)}
          bind:value={openRepeat}
          type={passwordType}
          autocomplete="new-password"
          autocapitalize="off"
          spellcheck={false}
        />
        <Input
          keepHint
          label={t('pdfprot.ownerPassword')}
          hint={t('pdfprot.ownerPasswordHint')}
          error={fieldError(ownerPassword)}
          bind:value={ownerPassword}
          type={passwordType}
          autocomplete="new-password"
          autocapitalize="off"
          spellcheck={false}
        />
        <Input
          label={t('pdfprot.ownerRepeat')}
          error={repeatError(ownerMismatch)}
          bind:value={ownerRepeat}
          type={passwordType}
          autocomplete="new-password"
          autocapitalize="off"
          spellcheck={false}
        />
        <Checkbox label={t('pdfprot.show')} bind:checked={showPasswords} />

        <fieldset class="rights" disabled={!hasOwner}>
          <legend>{t('pdfprot.rights')}</legend>
          <p class="hint">
            {hasOwner ? t('pdfprot.rightsHint') : t('pdfprot.rightsNeedOwner')}
          </p>
          <Select label={t('pdfprot.print')} options={printOptions} bind:value={print} />
          <Checkbox label={t('pdfprot.copy')} bind:checked={copy} />
          <Checkbox label={t('pdfprot.edit')} bind:checked={edit} />
          <Checkbox label={t('pdfprot.annotate')} bind:checked={annotate} />
          <Checkbox label={t('pdfprot.assemble')} bind:checked={assemble} />
        </fieldset>

        <p class="warning">{t('pdfprot.noRecovery')}</p>
        {#if addProblem === 'no-password' || addProblem === 'same-passwords' || addProblem === 'nothing-to-protect'}
          <p class="hint">{optionsProblemText(addProblem)}</p>
        {:else if needsRepeat}
          <p class="hint">{t('pdfprot.problem.repeat')}</p>
        {/if}
      </div>
    {:else if modeIssue === undefined && protection === 'restricted'}
      <div class="options">
        <p class="hint">{t('pdfprot.noPasswordNeeded')}</p>
      </div>
    {:else if modeIssue === undefined}
      <div class="options">
        <Input
          keepHint
          label={t('pdfprot.password')}
          hint={t('pdfprot.passwordHint')}
          bind:value={removePassword}
          type={passwordType}
          autocomplete="off"
          autocapitalize="off"
          spellcheck={false}
        />
        <Checkbox label={t('pdfprot.show')} bind:checked={showPasswords} />
      </div>
    {/if}

    <div class="actions">
      <Button data-action="start" disabled={!canStart} onclick={() => void start()}>
        {t(mode === 'add' ? 'pdfprot.start.add' : 'pdfprot.start.remove')}
      </Button>
      <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
        {t('pdf.action.cancel')}
      </Button>
    </div>
  {/if}

  {#if working}
    <Progress
      hideLabel
      label={t('pdf.progress')}
      value={completed}
      max={total}
      valueText={t('pdf.progress.steps', { completed: Math.floor(completed), total })}
    />
  {/if}

  <LiveStatus {status} {error} />

  {#if result !== undefined}
    <section class="results" aria-labelledby="pdfprot-result">
      <h2 id="pdfprot-result" class="sub">{t('pdfprot.result')}</h2>
      <p class="file">
        <span class="file-name">{result.name}</span>
        <span class="meta">{formatBytes(result.size, i18n.locale)}</span>
        <Button
          href={result.url}
          download={result.name}
          aria-label={t('pdfprot.downloadFile', { name: result.name })}
        >
          {t('pdf.action.download')}
        </Button>
      </p>
    </section>
  {/if}
</ToolFrame>

<style>
  .file {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
    align-items: baseline;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .meta {
    font: 13px var(--k-font-mono);
    color: var(--k-fg-muted);
  }

  .options {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    max-width: 40rem;
  }

  .rights {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
    margin: 0;
    padding: var(--k-space-3) var(--k-space-4);
    border: 1px solid var(--k-line-strong);
  }

  .rights legend {
    padding: 0 var(--k-space-2);
    font-weight: 500;
  }

  .hint {
    margin: 0;
    color: var(--k-fg-muted);
  }

  .warning {
    margin: 0;
    font-weight: 500;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  .results {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
  }

  .sub {
    margin: 0;
    font-size: 20px;
    font-weight: 500;
  }

  .file-name {
    flex: 1 1 12rem;
  }
</style>
