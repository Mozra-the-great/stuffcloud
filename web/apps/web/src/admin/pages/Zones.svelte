<script lang="ts">
  import { Button, Input, Table } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import Ask from '../../account/desk/Ask.svelte';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import type { FieldErrors } from '../../account/desk/lists.ts';
  import Step from '../../account/desk/Step.svelte';
  import { focusField } from '../../account/focus.ts';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import { t, type ZonesKey } from '../../i18n/pages/zones.ts';
  import { errorsOf } from '../compare.ts';
  import { readHeldNames, type HeldName, type HeldNames } from '../held-names.ts';
  import { hostingMovesText, type HostingMoves } from '../hosting-moves.ts';
  import type { AdminPageProps } from '../pages.ts';
  import {
    changesOf,
    deleteZone,
    describe,
    domainOf,
    invalidTexts,
    isDomain,
    NEW_ZONE,
    putZone,
    readZones,
    toDraft,
    toSettings,
    whoText,
    type Stranded,
    type Zone,
    type ZoneSettings,
    type ZoneWrite,
  } from '../zones.ts';
  import DerivedNames from '../zones/DerivedNames.svelte';
  import HeldNamesStep from '../zones/HeldNames.svelte';
  import SitesInTheWay from '../zones/SitesInTheWay.svelte';
  import ZoneFields from '../zones/ZoneFields.svelte';

  /**
   * The zones (#46): every write is asked for twice, first as a dry run that shows what changes, and always
   * with the version it is based on.
   */
  let { session, onsignedout, onforbidden }: AdminPageProps = $props();

  /** A write that is about to happen. */
  interface Plan {
    readonly domain: string;
    /** The version it is based on; `undefined` for a new zone. */
    readonly base: Zone | undefined;
    readonly wanted: ZoneSettings;
    /** The zone as the dry run says it will be; `undefined` when only the switch of the list was pressed. */
    readonly after: Zone | undefined;
    /** The name of a deleted site that the zone takes. */
    readonly held?: HeldName | undefined;
    /** What the dry run says about sites whose owners may not host here any more, or may again. */
    readonly hosting?: HostingMoves | undefined;
  }

  type Phase =
    | { readonly kind: 'list' }
    /** `base`: the zone that is changed; `undefined` for a new one. */
    | { readonly kind: 'form'; readonly base: Zone | undefined }
    | ({ readonly kind: 'confirm' } & Plan)
    | { readonly kind: 'remove'; readonly zone: Zone }
    /** The names of deleted sites that are kept in the zone. */
    | { readonly kind: 'held'; readonly domain: string; readonly first: HeldNames }
    | {
        readonly kind: 'blocked';
        readonly domain: string;
        readonly stranded: Stranded;
        /** Where it came from, to go back to. */
        readonly back: Phase;
        /** For a delete: the zone that could be disabled instead. */
        readonly disable?: Zone | undefined;
      }
    | ({ readonly kind: 'conflict'; readonly theirs: Zone; readonly unsure: boolean } & Plan);

  const LIST: Phase = { kind: 'list' };

  const uid = $props.id();
  const desk = new Desk<Zone>(
    () => readZones(session),
    () => ({ onsignedout, onforbidden }),
  );

  let phase = $state.raw<Phase>(LIST);
  let box: HTMLElement | undefined = $state();
  /** The domain of a new zone, as it is typed. */
  let typed = $state('');
  let draft = $state(toDraft(NEW_ZONE));
  let errors = $state.raw<FieldErrors>({});

  const find = (name: string): Zone | undefined => desk.items?.find((one) => one.domain === name);
  const addressBelow = (base: string): string =>
    t('zones.address', { name: t('zones.sampleName'), base });

  async function show(to: Phase): Promise<void> {
    phase = to;
    await desk.arrive();
  }

  /** Opens the form, for a new zone or with the settings of one. */
  function fill(base: Zone | undefined, settings: ZoneSettings): Promise<void> {
    draft = toDraft(settings);
    errors = {};
    return show({ kind: 'form', base });
  }

  function start(work: () => Promise<unknown>): void {
    desk.clear();
    void desk.run(work);
  }

  const leave = (to: Phase) => (): void => {
    desk.clear();
    void show(to);
  };

  function edited(name: string): void {
    errors = { ...errors, [name]: undefined };
    desk.clear();
  }

  /** The other zone whose sites are where those of this one would be. */
  function baseTaken(own: string, { sub_level: label }: ZoneSettings): string {
    const base = label === null ? own : `${label}.${own}`;
    const other = desk.items?.find((one) => one.siteBase === base && one.domain !== own);
    return other === undefined
      ? t('zones.baseTakenUnknown')
      : t('zones.baseTaken', { domain: other.domain });
  }

  /** The fields an answer complains about; `undefined` when it is about none of the form. */
  function wrongFields(plan: Plan, answer: ZoneWrite): FieldErrors | undefined {
    if (answer.kind === 'domain') {
      return { domain: () => t('zones.domainInvalid') };
    }
    if (answer.kind === 'conflict') {
      return { sub_level: () => baseTaken(plan.domain, plan.wanted) };
    }
    return answer.kind === 'fields'
      ? errorsOf({ invalid: invalidTexts(plan.wanted) }, answer.fields)
      : undefined;
  }

  /** Back to the form, at the first field that is wrong. */
  async function correct(base: Zone | undefined, found: FieldErrors): Promise<void> {
    errors = found;
    phase = { kind: 'form', base };
    await tick();
    focusField(box, String(Object.keys(found)[0]));
  }

  /**
   * After a write that met another version, or had no answer (`unsure`): reads the list again. It may be done
   * already, nothing may have arrived, or the zone is another one now, and then the visitor decides.
   */
  async function settle(plan: Plan, unsure: boolean): Promise<void> {
    const { base, wanted } = plan;
    if (!(await desk.load())) {
      if (unsure && desk.silent && !desk.closed()) {
        desk.notice = (): string => t('list.lost');
      }
      return;
    }
    const now = find(plan.domain);
    const same = now !== undefined && changesOf(now.settings, wanted).length === 0;
    if (same && (unsure || base !== undefined)) {
      await finish(plan);
    } else if (now === undefined && base !== undefined) {
      desk.notice = (): string => t('list.gone');
      await show(LIST);
    } else if (now === undefined || now.etag === base?.etag) {
      desk.notice = (): string => t(unsure ? 'list.notDone' : 'list.changed');
    } else if (base === undefined) {
      await correct(undefined, { domain: () => t('zones.domainTaken') });
    } else {
      await show({ ...plan, kind: 'conflict', theirs: now, unsure });
    }
  }

  async function finish({ domain: name, base }: Plan): Promise<void> {
    desk.result = (): string =>
      t(base === undefined ? 'zones.created' : 'zones.changed', { domain: name });
    typed = '';
    await show(LIST);
  }

  /** The change is saved, so the list has it; what it takes away may not be gone yet. */
  async function stillServed(): Promise<void> {
    typed = '';
    await desk.load();
    if (!desk.closed()) {
      desk.notice = (): string => t('list.stillServed');
      await show(LIST);
    }
  }

  /** What an answer that is no success means for the page; `back` is where a refusal leads back to. */
  async function refuse(
    plan: Plan,
    answer: Exclude<ZoneWrite, { readonly kind: 'done' }>,
    back: Phase,
    dryRun: boolean,
  ): Promise<void> {
    const found = wrongFields(plan, answer);
    if (found !== undefined) {
      draft = toDraft(plan.wanted);
      await correct(plan.base, found);
    } else if (answer.kind === 'stranded') {
      await show({ kind: 'blocked', domain: plan.domain, stranded: answer, back });
    } else if (answer.kind === 'still-served') {
      await stillServed();
    } else if (answer.kind === 'changed' || (answer.kind === 'unreachable' && !dryRun)) {
      await settle(plan, answer.kind === 'unreachable');
    } else if (answer.kind !== 'domain') {
      await desk.stop(answer, {});
    }
  }

  /** Asks the server what the form would do, and shows it. */
  async function review(base: Zone | undefined): Promise<undefined> {
    desk.clear();
    const name = base?.domain ?? domainOf(typed);
    const wanted = toSettings(draft);
    const answer = await putZone(session, name, wanted, base, true);
    if (desk.closed()) {
      return;
    }
    if (answer.kind !== 'done') {
      const plan = { domain: name, base, wanted, after: undefined };
      await refuse(plan, answer, { kind: 'form', base }, true);
    } else if (answer.unchanged) {
      desk.result = (): string => t('admin.previewNone');
    } else {
      const { zone: after, heldName: held, hosting } = answer;
      await show({ kind: 'confirm', domain: name, base, wanted, after, held, hosting });
    }
  }

  async function save(plan: Plan): Promise<void> {
    const answer = await putZone(session, plan.domain, plan.wanted, plan.base, false);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await desk.load();
      if (!desk.closed()) {
        await finish(plan);
      }
    } else {
      await refuse(plan, answer, origin(plan), false);
    }
  }

  /** Where the question before a write came from. */
  const origin = ({ base, after }: Plan): Phase =>
    after === undefined ? LIST : { kind: 'form', base };

  const toggle = (zone: Zone): Phase => ({
    kind: 'confirm',
    domain: zone.domain,
    base: zone,
    wanted: { ...zone.settings, enabled: !zone.settings.enabled },
    after: undefined,
  });

  async function remove(zone: Zone, dryRun: boolean): Promise<void> {
    const { domain: name } = zone;
    const answer = await deleteZone(session, zone, dryRun);
    const done = (): string => t('zones.deleted', { domain: name });
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'stranded') {
      const disable = zone.settings.enabled ? zone : undefined;
      await show({ kind: 'blocked', domain: name, stranded: answer, back: LIST, disable });
    } else if (answer.kind === 'still-served') {
      await stillServed();
    } else if (answer.kind !== 'done') {
      await desk.stop(
        answer,
        {},
        dryRun
          ? undefined
          : (_before, now) => () =>
              now.some((one) => one.domain === name) ? t('list.notDone') : done(),
      );
      await show(LIST);
    } else if (dryRun) {
      await show({ kind: 'remove', zone });
    } else {
      desk.result = done;
      await desk.load();
      await show(LIST);
    }
  }

  async function openHeld(domain: string): Promise<void> {
    const first = await readHeldNames(session, domain);
    if (desk.closed()) {
      return;
    }
    await (first.kind === 'read' ? show({ kind: 'held', domain, first }) : desk.stop(first, {}));
  }

  /** The question, what it means and the button of a write. */
  function question({ base, after, wanted }: Plan): readonly [ZonesKey, string, ZonesKey] {
    if (after !== undefined) {
      const what = t('zones.whatWrite', { address: addressBelow(after.siteBase) });
      return base === undefined
        ? ['zones.askCreate', what, 'zones.new']
        : ['zones.askChange', what, 'admin.save'];
    }
    return wanted.enabled
      ? ['zones.askEnable', t('zones.whatEnable'), 'zones.enable']
      : ['zones.askDisable', t('zones.whatDisable'), 'zones.disable'];
  }

  const opens = ({ base, wanted }: Plan): boolean =>
    wanted.public_sites && base?.settings.public_sites !== true;

  /** The zone may have public sites, and they come back with it. */
  const reopens = ({ base, wanted }: Plan): boolean =>
    base?.settings.enabled === false && base.settings.public_sites && wanted.enabled;
</script>

{#snippet managed(zone: Zone | undefined)}
  {#if zone?.managed}
    <p>{t('admin.managed.hint')}</p>
  {/if}
{/snippet}

<div class="zones" bind:this={box}>
  <DeskFrame {desk}>
    {#snippet children(items: readonly Zone[])}
      {#if phase.kind === 'list'}
        <Step {desk} title={t('zones.list')}>
          <Table
            stack
            caption={t('zones.list')}
            captionHidden
            empty={t('zones.empty')}
            columns={[
              { key: 'domain', label: t('zones.domain'), rowHeader: true },
              { key: 'addresses', label: t('zones.addresses') },
              { key: 'state', label: t('zones.state') },
              { key: 'who', label: t('zones.who') },
              { key: 'open', label: t('zones.public') },
              { key: 'zone', label: t('list.actions'), labelHidden: true },
            ]}
            rows={items.map((zone) => ({
              domain: zone.domain,
              addresses: addressBelow(zone.siteBase),
              state: t(zone.settings.enabled ? 'zones.stateOn' : 'zones.stateOff'),
              who: whoText(zone.settings),
              open: t(zone.settings.public_sites ? 'zones.on' : 'zones.off'),
              zone,
            }))}
          >
            {#snippet cell({ row, column, value })}
              {#if column.key === 'zone'}
                {@const zone: Zone = row.zone}
                {@const { enabled } = zone.settings}
                <div class="actions">
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t('zones.editOne', { domain: zone.domain })}
                    onclick={() => {
                      desk.clear();
                      void fill(zone, zone.settings);
                    }}
                  >
                    {t('zones.edit')}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t(enabled ? 'zones.disableOne' : 'zones.enableOne', {
                      domain: zone.domain,
                    })}
                    onclick={leave(toggle(zone))}
                  >
                    {t(enabled ? 'zones.disable' : 'zones.enable')}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t('zones.heldOne', { domain: zone.domain })}
                    onclick={() => {
                      start(() => openHeld(zone.domain));
                    }}
                  >
                    {t('zones.held')}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t('zones.deleteOne', { domain: zone.domain })}
                    onclick={() => {
                      start(() => remove(zone, true));
                    }}
                  >
                    {t('zones.delete')}
                  </Button>
                </div>
              {:else}
                {value}
              {/if}
            {/snippet}
          </Table>
          <div>
            <Button
              disabled={desk.working}
              onclick={() => {
                desk.clear();
                typed = '';
                void fill(undefined, NEW_ZONE);
              }}
            >
              {t('zones.new')}
            </Button>
          </div>
        </Step>
      {:else if phase.kind === 'form'}
        {@const { base } = phase}
        <Step
          {desk}
          title={base === undefined ? t('zones.new') : t('zones.editOne', { domain: base.domain })}
        >
          <p id="{uid}-form">
            {t('zones.formWhat')}
          </p>
          {@render managed(base)}
          {#if base !== undefined}
            <DerivedNames zone={base} />
          {/if}
          <AccountForm
            labelledby="{uid}-form"
            submit={t('zones.continue')}
            working={t('factor.working')}
            check={() => {
              if (base !== undefined || isDomain(domainOf(typed))) {
                return undefined;
              }
              errors = { ...errors, domain: () => t('zones.domainInvalid') };
              return 'domain';
            }}
            send={() => review(base)}
          >
            {#if base === undefined}
              <Input
                keepHint
                label={t('zones.domain')}
                hint={t('zones.domainHint')}
                name="domain"
                autocomplete="off"
                autocapitalize="none"
                spellcheck="false"
                error={errors['domain']?.() ?? ''}
                oninput={() => {
                  edited('domain');
                }}
                bind:value={typed}
              />
            {/if}
            <ZoneFields bind:draft {errors} {edited} />
          </AccountForm>
          <div>
            <Button variant="secondary" onclick={leave(LIST)}>{t('factor.cancel')}</Button>
          </div>
        </Step>
      {:else if phase.kind === 'confirm'}
        {@const plan = phase}
        {@const [title, what, action] = question(plan)}
        <Ask
          {desk}
          title={t(title, { domain: plan.domain })}
          {what}
          action={t(action)}
          danger={title === 'zones.askDisable'}
          onconfirm={() => save(plan)}
          oncancel={() => void show(origin(plan))}
        >
          {#if opens(plan)}
            <p><strong>{t('zones.public')}</strong></p>
            <p>{t('zones.publicOn')}</p>
          {/if}
          {#if reopens(plan)}
            <p>{t('zones.publicAgain')}</p>
          {/if}
          {#if plan.held !== undefined}
            <p>{t('zones.heldBase', { address: plan.held.address })}</p>
          {/if}
          {#if plan.hosting !== undefined}
            {#each hostingMovesText(plan.hosting) as line (line)}
              <p>{line}</p>
            {/each}
          {/if}
          {@render managed(plan.base)}
          {#if plan.base === undefined}
            <Table
              stack
              caption={t('zones.settings')}
              columns={[
                { key: 'name', label: t('admin.field'), rowHeader: true },
                { key: 'text', label: t('admin.then') },
              ]}
              rows={describe(plan.wanted).map(({ label, text }) => ({ name: t(label), text }))}
            />
          {:else if plan.after !== undefined}
            {@render compared(
              t('admin.previewTable'),
              t('admin.now'),
              t('admin.then'),
              plan.base.settings,
              plan.wanted,
            )}
          {/if}
          {#if plan.after !== undefined}
            <DerivedNames zone={plan.after} />
          {/if}
        </Ask>
      {:else if phase.kind === 'remove'}
        {@const { zone } = phase}
        <Ask
          {desk}
          title={t('zones.askDelete', { domain: zone.domain })}
          what={t('zones.whatDelete')}
          action={t('zones.delete')}
          onconfirm={() => remove(zone, false)}
          oncancel={() => void show(LIST)}
        >
          {@render managed(zone)}
        </Ask>
      {:else if phase.kind === 'held'}
        {@const { domain, first } = phase}
        <HeldNamesStep {session} {desk} {domain} {first} onback={leave(LIST)} />
      {:else if phase.kind === 'blocked'}
        {@const { domain: name, stranded, back, disable } = phase}
        <Step {desk} title={t('zones.blocked')}>
          <SitesInTheWay
            what={t('zones.blockedWhat', { domain: name, count: stranded.total })}
            {stranded}
          />
          <div class="actions">
            <Button onclick={leave(back)}>
              {t(back.kind === 'form' ? 'zones.backToForm' : 'zones.backToList')}
            </Button>
            {#if disable !== undefined}
              <Button variant="secondary" onclick={leave(toggle(disable))}>
                {t('zones.disableInstead')}
              </Button>
            {/if}
          </div>
        </Step>
      {:else}
        {@const { theirs, wanted, unsure } = phase}
        <Step {desk} title={t('admin.conflict')}>
          <p>{t(unsure ? 'admin.unsureWhat' : 'admin.conflictWhat')}</p>
          {@render compared(
            t('admin.conflictTable'),
            t('admin.theirs'),
            t('admin.yours'),
            theirs.settings,
            wanted,
          )}
          <div class="actions">
            <Button
              onclick={() => {
                desk.clear();
                void fill(theirs, theirs.settings);
              }}
            >
              {t('admin.takeTheirs')}
            </Button>
            <Button
              variant="secondary"
              onclick={() => {
                desk.clear();
                desk.notice = (): string => t('admin.saveAgain');
                void fill(theirs, wanted);
              }}
            >
              {t('admin.keepYours')}
            </Button>
          </div>
        </Step>
      {/if}
    {/snippet}
  </DeskFrame>
</div>

{#snippet compared(
  caption: string,
  before: string,
  after: string,
  from: ZoneSettings,
  to: ZoneSettings,
)}
  <Table
    stack
    {caption}
    columns={[
      { key: 'name', label: t('admin.field'), rowHeader: true },
      { key: 'before', label: before },
      { key: 'after', label: after },
    ]}
    rows={changesOf(from, to).map((row) => ({
      name: t(row.label),
      before: row.before,
      after: row.after,
    }))}
  />
{/snippet}

<style>
  .zones {
    width: 100%;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  strong {
    font-weight: 500;
  }
</style>
