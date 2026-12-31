<script lang="ts">
  import { Button, Checkbox, Input, Textarea } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import type { Desk } from '../../account/desk/desk.svelte.ts';
  import Step from '../../account/desk/Step.svelte';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import type { SessionStore } from '../../account/session.ts';
  import { t } from '../../i18n/pages/reports.ts';
  import type { FieldErrors } from '../groups.ts';
  import { MAX_MESSAGE, MAX_NOTE, writeBlock, type Block, type ReportedSite } from '../reports.ts';
  import { firstOf, refusedTexts, tooLong } from './fields.ts';
  import Said from './Said.svelte';

  /** What is said about the block of a site, or a new block without a report (#55, ADR 0084). */
  interface Props {
    session: SessionStore;
    desk: Desk<ReportedSite>;
    /** `undefined`: a new one. */
    block: Block | undefined;
    /** Back to the list, which is read again when something may have changed. */
    onback: (changed: boolean) => Promise<void>;
  }

  let { session, desk, block, onback }: Props = $props();

  const uid = $props.id();
  const start = untrack(() => block);
  let address = $state('');
  let note = $state(start?.note ?? '');
  let message = $state(start?.message ?? '');
  let appealNote = $state(start?.appealNote ?? '');
  let blockContent = $state(start?.blockContent ?? true);
  let errors = $state.raw<FieldErrors>({});

  const where = $derived(block?.site.address ?? address.trim());

  function edited(name: string): void {
    errors = { ...errors, [name]: undefined };
  }

  function check(): string | undefined {
    desk.clear();
    if (where === '') {
      errors = { address: (): string => t('reports.addressMissing') };
      return 'address';
    }
    errors = tooLong({ note, message, appeal_note: appealNote });
    return firstOf(errors);
  }

  async function send(): Promise<string | undefined> {
    const site = where;
    // Without a dot it would be the number of a site, which nobody means here.
    if (!site.includes('.')) {
      errors = { address: (): string => t('reports.addressUnknown') };
      return 'address';
    }
    const text = { note, message, appealNote, blockContent };
    const id = block === undefined ? site : String(block.site.id);
    const answer = await writeBlock(session, id, block?.etag, text);
    if (desk.closed()) {
      return undefined;
    }
    if (answer.kind === 'done') {
      const key = block === undefined ? 'reports.doneBlocked' : 'reports.saved';
      await onback(true);
      desk.result = (): string => t(key, { address: site });
      return undefined;
    }
    if (answer.kind === 'still-served') {
      await onback(true);
      desk.notice = (): string => t('list.stillServed');
      return undefined;
    }
    if (block === undefined && (answer.kind === 'gone' || answer.kind === 'changed')) {
      const key = answer.kind === 'gone' ? 'reports.addressUnknown' : 'reports.alreadyBlocked';
      errors = { address: (): string => t(key) };
      return 'address';
    }
    const wrong = answer.kind === 'fields' ? refusedTexts(answer.fields) : undefined;
    if (wrong !== undefined) {
      errors = wrong;
      return firstOf(wrong);
    }
    await desk.stop(answer, { unreachable: () => t('reports.unsure') });
    if (answer.kind === 'gone' || answer.kind === 'changed') {
      await onback(false);
    }
    return undefined;
  }
</script>

<Step
  {desk}
  title={block === undefined ? t('reports.blockNew') : t('reports.block', { address: where })}
>
  {#if block === undefined}
    <p>{t('reports.blockNewWhat')}</p>
  {:else if block.appeal !== undefined}
    <Said appeal={block.appeal} />
  {/if}
  <span id="{uid}-form" hidden>{t('reports.blockNew')}</span>
  <AccountForm
    labelledby="{uid}-form"
    submit={t(block === undefined ? 'reports.takeDown' : 'reports.save')}
    danger={block === undefined}
    working={t('factor.working')}
    {check}
    {send}
  >
    {#if block === undefined}
      <Input
        keepHint
        label={t('reports.address')}
        hint={t('reports.addressHint')}
        name="address"
        autocomplete="off"
        autocapitalize="none"
        spellcheck={false}
        error={errors['address']?.() ?? ''}
        oninput={() => {
          edited('address');
        }}
        bind:value={address}
      />
    {/if}
    <Textarea
      keepHint
      label={t('reports.note')}
      hint={t('reports.noteHint', { max: MAX_NOTE })}
      name="note"
      rows={3}
      error={errors['note']?.() ?? ''}
      oninput={() => {
        edited('note');
      }}
      bind:value={note}
    />
    <Textarea
      keepHint
      label={t('reports.message')}
      hint={t('reports.messageHint', { max: MAX_MESSAGE })}
      name="message"
      rows={3}
      error={errors['message']?.() ?? ''}
      oninput={() => {
        edited('message');
      }}
      bind:value={message}
    />
    {#if block !== undefined}
      <Textarea
        keepHint
        label={t('reports.appealNote')}
        hint={t('reports.appealNoteHint', { max: MAX_NOTE })}
        name="appeal_note"
        rows={3}
        error={errors['appeal_note']?.() ?? ''}
        oninput={() => {
          edited('appeal_note');
        }}
        bind:value={appealNote}
      />
    {/if}
    <Checkbox
      label={t('reports.blockContent')}
      hint={t('reports.blockContentHint')}
      name="block_content"
      bind:checked={blockContent}
    />
  </AccountForm>
  <div>
    <Button
      variant="secondary"
      onclick={() => {
        desk.clear();
        void onback(false);
      }}
    >
      {t('reports.back')}
    </Button>
  </div>
</Step>
