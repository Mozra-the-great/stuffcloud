<script lang="ts" generics="Value extends object, Draft extends object">
  import { Button, StatusMessage, toast } from '@mozra-the-great/kern';
  import { onMount, tick, type Snippet } from 'svelte';
  import { failureText } from '../account/failure.ts';
  import { focusField, keepingFocus } from '../account/focus.ts';
  import AccountForm from '../account/pages/AccountForm.svelte';
  import StepUp from '../account/second-factor/StepUp.svelte';
  import { i18n } from '../i18n/index.ts';
  import { t, type AdminKey } from '../i18n/pages/admin.ts';
  import { differences, errorsOf, type Difference } from './compare.ts';
  import Differences from './Differences.svelte';
  import type { FieldErrors, SettingsGroup } from './groups.ts';
  import type { AdminPageProps } from './pages.ts';
  import { readSettings, writeSettings, type Version, type WriteResult } from './settings.ts';

  /** One settings group as a form: preview, save, reset, and a conflict instead of overwriting (SPEC 10.2). */
  interface Props extends AdminPageProps {
    group: SettingsGroup<Value, Draft>;
    /** What a reset does, asked before it. */
    resetWhat: AdminKey;
    /** Told what is on the server, after reading, saving and resetting it. */
    onversion?: (value: Value | undefined) => void;
    /** The fields. `edited` is called with the name of a field that changed. */
    fields: Snippet<[draft: Draft, errors: FieldErrors, edited: (name: string) => void]>;
  }

  let {
    session,
    login,
    headingId,
    onsignedout,
    onforbidden,
    group,
    resetWhat,
    onversion,
    fields,
  }: Props = $props();

  /** What the visitor asked for. */
  type Intent = 'preview' | 'save' | 'reset' | Question;
  /** What is asked before it is done. */
  type Question = 'ask-save' | 'ask-reset';

  /** These change nothing: they ask the server what would happen. */
  const isDry = (intent: Intent): boolean => intent === 'preview' || isQuestion(intent);
  const isQuestion = (intent: unknown): intent is Question =>
    intent === 'ask-save' || intent === 'ask-reset';

  /** What a write does to accounts, where the server says it. */
  type Effects = Partial<Pick<Extract<WriteResult<Value>, { kind: 'written' }>, 'lost' | 'demand'>>;

  type Phase = 'form' | Question | 'conflict' | { readonly stepUp: Intent };

  let base = $state.raw<Version<Value> | undefined>();
  // svelte-ignore state_referenced_locally
  let draft = $state(group.toDraft(group.defaults));
  let phase = $state.raw<Phase>('form');
  let errors = $state.raw<FieldErrors>({});
  let preview = $state.raw<readonly Difference[]>([]);
  /** What the change would do to accounts, as the question says it. */
  let effects = $state.raw<Effects>({});
  /** The version somebody else has written, while the visitor decides. */
  let theirs = $state.raw<Version<Value> | undefined>();
  /** What was sent without an answer. */
  let lost = $state<Intent | undefined>();
  /** The conflict was found while looking for a lost answer: the change may be the visitor's own. */
  let unsure = $state(false);
  let silent = $state(false);
  let working = $state(false);
  // Functions, so that the texts follow the language of the page.
  let notice = $state.raw<(() => string) | undefined>();
  let result = $state.raw<(() => string) | undefined>();
  let heading: HTMLElement | undefined = $state();
  let box: HTMLElement | undefined = $state();
  let open = true;
  const closed = (): boolean => !open;

  /** The result line is about a preview: nothing was saved. */
  let previewed = $state(false);

  const message = $derived(notice?.() ?? '');
  const outcome = $derived(result?.() ?? '');
  const valueOf = (version: Version<Value> | undefined): Value | undefined =>
    version?.value ?? group.defaults;
  const rows = (value: Value | undefined): ReturnType<typeof group.describe> =>
    group.describe(value);
  const yours = $derived(lost === 'reset' ? group.defaults : group.toValue(draft));
  const conflicting = $derived(differences(rows(valueOf(theirs)), rows(yours), t('admin.none')));

  function effectTexts({ lost: logins, demand }: Effects): string[] {
    const texts: string[] = [];
    if (logins !== undefined) {
      texts.push(t('admin.lostLogins', { count: logins.accounts }));
      if (logins.alone > 0) {
        texts.push(t('admin.lostAlone', { count: logins.alone }));
      }
    }
    if (demand !== undefined && demand.toSetUp > 0) {
      texts.push(t('admin.factor.toSetUp', { count: demand.toSetUp }));
    }
    if (demand !== undefined && demand.locked > 0) {
      texts.push(t('admin.factor.locked', { count: demand.locked }));
    }
    if (demand !== undefined && demand.toProvider > 0) {
      texts.push(t('admin.factor.toProvider', { count: demand.toProvider }));
    }
    return texts;
  }

  function clear(): void {
    notice = undefined;
    result = undefined;
    preview = [];
    lost = undefined;
  }

  /** Takes a version of the server as the one the form is about. */
  function adopt(version: Version<Value>): void {
    base = version;
    onversion?.(version.value);
    draft = group.toDraft(valueOf(version));
    errors = {};
  }

  async function show(next: Phase): Promise<void> {
    phase = next;
    await tick();
    heading?.focus();
  }

  /** What is on the server now; `undefined` when the page cannot go on with it. */
  async function read(): Promise<Version<Value> | undefined> {
    const found = await readSettings(session, group.api);
    if (closed()) {
      return undefined;
    }
    if (found.kind === 'read') {
      return found.version;
    }
    if (found.kind === 'signed-out') {
      onsignedout();
    } else if (found.kind === 'forbidden') {
      onforbidden();
    } else {
      // Whatever else went wrong has a text (`failureText` knows every kind), so nothing ends in silence.
      notice = () => failureText(found);
    }
    return undefined;
  }

  async function load(): Promise<void> {
    silent = false;
    clear();
    const version = await read();
    if (version !== undefined) {
      adopt(version);
    } else {
      silent = !closed();
    }
  }

  onMount(() => {
    void load();
    return (): void => {
      open = false;
    };
  });

  /**
   * After a conflict or a lost answer: reads the group again. It may already be what the visitor wanted
   * (then it is done), as it was (then nothing arrived), or something else (then the visitor decides).
   */
  async function settle(intent: Intent): Promise<void> {
    const version = await read();
    if (version === undefined || base === undefined) {
      return;
    }
    unsure = lost !== undefined;
    const wanted = intent === 'reset' ? undefined : yours;
    if (
      wanted === undefined
        ? version.value === undefined
        : version.etag !== base.etag &&
          differences(rows(valueOf(version)), rows(wanted), '').length === 0
    ) {
      done(intent, version);
      await show('form');
    } else if (version.etag === base.etag) {
      clear();
      notice = () => t('admin.notSaved');
      await show('form');
    } else {
      clear();
      lost = intent === 'reset' ? 'reset' : undefined;
      theirs = version;
      await show('conflict');
    }
  }

  /** `marked`: what the write made of the mark "managed as code", when it changed it. */
  function done(
    intent: Intent,
    version: Version<Value>,
    unchanged = false,
    marked?: boolean,
    did: Effects = {},
  ): void {
    clear();
    adopt(version);
    previewed = false;
    result = () =>
      [
        t(unchanged ? 'admin.unchanged' : intent === 'reset' ? 'admin.resetDone' : 'admin.saved'),
        ...(marked === undefined
          ? []
          : [t(marked ? 'admin.managed.set' : 'admin.managed.cleared')]),
        ...effectTexts(did),
      ].join(' ');
  }

  /** Shows what the server did not take; the field to go on in. Without a field it is no mistake of the visitor. */
  async function correct(found: FieldErrors | undefined): Promise<string | undefined> {
    phase = 'form';
    if (found === undefined) {
      notice = () => failureText({ kind: 'refused' });
      return undefined;
    }
    errors = found;
    await tick();
    return Object.keys(found)[0];
  }

  /** Shows the outcome of a write; the field to go on in, when one was wrong. */
  async function take(intent: Intent, answer: WriteResult<Value>): Promise<string | undefined> {
    if (closed()) {
      if (answer.kind === 'written' && !isDry(intent)) {
        // The visitor has left the page; it happened all the same.
        toast.ok(t(intent === 'reset' ? 'admin.resetDone' : 'admin.saved'));
      }
      return undefined;
    }
    if (answer.kind === 'written') {
      previewed = intent === 'preview';
      if (isQuestion(intent)) {
        effects = answer;
        await show(intent);
      } else if (previewed) {
        preview = differences(rows(valueOf(base)), rows(yours), t('admin.none'));
        const count = preview.length;
        result = () =>
          [
            count === 0 ? t('admin.previewNone') : t('admin.previewSome', { count }),
            ...effectTexts(answer),
          ].join(' ');
        phase = 'form';
      } else {
        const back = phase !== 'form';
        done(intent, answer.version, answer.change === 'unchanged', answer.marked, answer);
        if (back) {
          await show('form');
        }
      }
    } else if (answer.kind === 'conflict') {
      await settle(intent === 'ask-reset' ? 'reset' : intent);
    } else if (answer.kind === 'own-factor-missing') {
      notice = () => t('admin.factor.ownMissing');
      if (phase !== 'form') {
        await show('form');
      }
    } else if (answer.kind === 'step-up-needed') {
      await show({ stepUp: intent });
    } else if (answer.kind === 'signed-out') {
      // Also when another tab has renewed the session: the frame finds out and loads the page again.
      onsignedout();
    } else if (answer.kind === 'forbidden') {
      onforbidden();
    } else if (answer.kind === 'secret') {
      const { problem } = answer;
      const { secret } = group;
      return secret === undefined
        ? correct(undefined)
        : correct({ [secret.field]: () => t(secret.texts[problem]) });
    } else if (answer.kind === 'fields') {
      return correct(errorsOf(group, answer.fields));
    } else {
      // Every other kind is a failure, and `failureText` has a text for each: nothing ends in silence.
      if (answer.kind === 'unreachable' && !isDry(intent)) {
        lost = intent;
        notice = () => t('admin.lost');
      } else {
        // Whoever pressed "Save" and gets no question has to hear that nothing was saved.
        notice = () =>
          [failureText(answer), ...(intent === 'ask-save' ? [t('admin.nothingSaved')] : [])].join(
            ' ',
          );
      }
      if (typeof phase === 'object') {
        // The password is confirmed; what is left is to try again.
        await show(intent === 'reset' ? 'ask-reset' : 'form');
      }
    }
    return undefined;
  }

  async function send(intent: Intent): Promise<string | undefined> {
    clear();
    if (base === undefined) {
      return undefined;
    }
    return take(
      intent,
      await writeSettings(
        session,
        group.api,
        intent === 'reset' || intent === 'ask-reset' ? undefined : yours,
        base,
        isDry(intent),
      ),
    );
  }

  /** Saves, or asks first when the change is one that the group asks about. */
  function save(): Promise<string | undefined> {
    const before = valueOf(base);
    const asks =
      before !== undefined && group.asksFirst?.when(before, group.toValue(draft)) === true;
    return send(asks ? 'ask-save' : 'save');
  }

  /** The answer to a question is yes; a field that the server does not take after all gets the focus. */
  async function goAhead(intent: 'save' | 'reset'): Promise<void> {
    const wrong = await send(intent);
    if (wrong !== undefined) {
      focusField(box, wrong);
    }
  }

  /** For the buttons outside the form. */
  async function run(work: () => Promise<unknown>): Promise<void> {
    if (working) {
      return;
    }
    working = true;
    await keepingFocus(async () => {
      await work();
      working = false;
      await tick();
    });
  }

  function edited(name: string): void {
    errors = { ...errors, [name]: undefined };
    preview = [];
    result = undefined;
  }

  function checkFields(): string | undefined {
    errors = group.check(draft);
    return Object.keys(errors)[0];
  }

  /** The version of the server replaces what was typed, or what was typed goes on, on top of that version. */
  async function decide(keep: 'theirs' | 'yours'): Promise<void> {
    if (theirs === undefined) {
      return;
    }
    const reset = lost === 'reset';
    clear();
    if (keep === 'theirs') {
      adopt(theirs);
    } else {
      base = theirs;
      notice = () => t(reset ? 'admin.resetAgain' : 'admin.saveAgain');
    }
    theirs = undefined;
    await show('form');
  }
</script>

<div class="group" bind:this={box}>
  {#if base === undefined}
    {#if silent}
      <div>
        <Button variant="secondary" onclick={() => void load()}>{t('admin.retry')}</Button>
      </div>
    {:else}
      <p>{t('admin.loading')}</p>
    {/if}
  {:else}
    {#if typeof phase === 'object'}
      {@const { stepUp } = phase}
      <StepUp
        {session}
        {login}
        notify={(next: (() => string) | undefined) => {
          notice = next;
        }}
        onconfirmed={async () => {
          // The form is back with what the server does not take: the visitor goes on there.
          const wrong = await send(stepUp);
          if (wrong !== undefined) {
            focusField(box, wrong);
          }
        }}
        onsignedout={async () => {
          onsignedout();
          await tick();
        }}
        oncancel={() => {
          clear();
          void show('form');
        }}
      />
    {:else if isQuestion(phase)}
      {@const saving = phase === 'ask-save' ? group.asksFirst : undefined}
      <h2 tabindex="-1" bind:this={heading}>{t(saving?.title ?? 'admin.askReset')}</h2>
      <p>{t(saving?.what ?? resetWhat)}</p>
      {#if effectTexts(effects).length > 0}
        <p>{effectTexts(effects).join(' ')}</p>
      {/if}
      {#if base.managed}
        <p>{t(saving === undefined ? 'admin.managed.reset' : 'admin.managed.hint')}</p>
      {/if}
      <div class="actions">
        <Button
          variant="danger"
          loading={working}
          loadingLabel={t('factor.working')}
          onclick={() => void run(() => goAhead(saving === undefined ? 'reset' : 'save'))}
        >
          {t(saving === undefined ? 'admin.reset' : 'admin.save')}
        </Button>
        <Button
          variant="secondary"
          disabled={working}
          onclick={() => {
            clear();
            void show('form');
          }}
        >
          {t('factor.cancel')}
        </Button>
      </div>
    {:else if phase === 'conflict'}
      <h2 tabindex="-1" bind:this={heading}>{t('admin.conflict')}</h2>
      <p>{t(unsure ? 'admin.unsureWhat' : 'admin.conflictWhat')}</p>
      <Differences
        caption={t('admin.conflictTable')}
        before={t('admin.theirs')}
        after={t('admin.yours')}
        rows={conflicting}
      />
      <div class="actions">
        <Button onclick={() => void decide('theirs')}>{t('admin.takeTheirs')}</Button>
        <Button variant="secondary" onclick={() => void decide('yours')}>
          {t('admin.keepYours')}
        </Button>
      </div>
    {:else}
      <h2 tabindex="-1" bind:this={heading}>{t('admin.settings')}</h2>
      <p class="note">
        {base.changed === undefined
          ? t('admin.never')
          : t('admin.changed', {
              date: i18n.date(base.changed, { dateStyle: 'medium', timeStyle: 'short' }),
            })}
      </p>
      {#if base.managed}
        <p>{t('admin.managed.hint')}</p>
      {/if}
      <AccountForm
        labelledby={headingId}
        submit={t('admin.save')}
        other={t('admin.preview')}
        working={t('factor.working')}
        check={checkFields}
        send={(other: boolean) => (other ? send('preview') : save())}
      >
        {@render fields(draft, errors, edited)}
      </AccountForm>
      <StatusMessage kind="status" tone={previewed ? 'default' : 'ok'} message={outcome} />
      {#if preview.length > 0}
        <Differences
          caption={t('admin.previewTable')}
          before={t('admin.now')}
          after={t('admin.then')}
          rows={preview}
        />
      {/if}
    {/if}
  {/if}
  <StatusMessage kind="alert" {message} />
  {#if base !== undefined}
    {#if lost !== undefined && phase !== 'conflict'}
      {@const intent = lost}
      <div>
        <Button
          variant="secondary"
          loading={working}
          loadingLabel={t('factor.working')}
          onclick={() => void run(() => settle(intent))}
        >
          {t('factor.check')}
        </Button>
      </div>
    {/if}
    {#if phase === 'form' && base.etag !== undefined}
      <div>
        <Button
          variant="ghost"
          loading={working}
          loadingLabel={t('factor.working')}
          onclick={() => {
            clear();
            void (group.takesLogins ? run(() => send('ask-reset')) : show('ask-reset'));
          }}
        >
          {t('admin.toReset')}
        </Button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .group {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
  }

  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  .note {
    font-size: var(--k-text-sm);
    color: var(--k-fg-muted);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
