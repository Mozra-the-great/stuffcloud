<script lang="ts">
  import { Button, Checkbox, Input, Select, Table } from '@mozra-the-great/kern';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import { ADMIN_PATH } from '../../account/paths.ts';
  import type { DeletionResult, Goes } from '../../account/data/data.ts';
  import Deletion from '../../account/data/Deletion.svelte';
  import StepUp from '../../account/second-factor/StepUp.svelte';
  import Ask from '../../account/desk/Ask.svelte';
  import { Desk, type Text } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import TokenTable from '../../account/tokens/TokenTable.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type AdminKey } from '../../i18n/pages/admin.ts';
  import Finder from '../Finder.svelte';
  import { hostingMovesText } from '../hosting-moves.ts';
  import { readLimits, type AccountLimits } from '../limits.ts';
  import LimitsStep from '../limits/LimitsStep.svelte';
  import type { AdminPageProps } from '../pages.ts';
  import {
    changePerson,
    deletePerson,
    endedText,
    factorText,
    isDemotion,
    isSearch,
    isThere,
    NO_FILTER,
    readPeople,
    readPerson,
    releasePerson,
    signedOutText,
    signOutPerson,
    STATES,
    toCheckText,
    type Change,
    type ChangeResult,
    type Filter,
    type Outcome,
    type Person,
    type State,
  } from '../people.ts';
  import {
    changeSignIn,
    readSignIn,
    signInText,
    signInWarnings,
    type SignInOutcome,
    type SignInResult,
  } from '../sign-in.ts';
  import { ROLE_TEXTS, ROLES, type Role } from '../resources.ts';

  /** The accounts of people: finding one, its role, and whether it can be used. */
  let { session, login, onsignedout, onforbidden }: AdminPageProps = $props();

  type Phase =
    | 'list'
    | { readonly kind: 'role'; readonly person: Person }
    | { readonly kind: 'limits'; readonly login: string; readonly limits: AccountLimits }
    /** `again` asks anew what the write would do, with the confirmed session. */
    | { readonly kind: 'step-up'; readonly again: () => Promise<undefined> }
    | { readonly kind: 'confirm'; readonly change: Change; readonly outcome: Outcome }
    | { readonly kind: 'sign-out'; readonly login: string }
    | { readonly kind: 'release'; readonly login: string }
    | {
        readonly kind: 'sign-in';
        readonly person: Person;
        /** The version the visitor was told about. */
        readonly etag: string;
        readonly outcome: SignInOutcome;
      }
    | { readonly kind: 'delete'; readonly person: Person; readonly goes: Goes };

  const STATE_TEXTS: Readonly<Record<State, AdminKey>> = {
    active: 'admin.people.active',
    disabled: 'admin.people.disabled',
  };

  const uid = $props.id();

  /** The filter the list was read with; the form may already say something else. */
  let filter = $state.raw<Filter>(NO_FILTER);
  /** Whether the form of the filter is open. */
  let finding = $state(false);
  /** Where the pages before this one ended: the last one is the start of this page. */
  let starts = $state.raw<readonly string[]>([]);
  let next = $state<string | undefined>();

  const desk = new Desk<Person>(
    async () => {
      const found = await readPeople(session, filter, starts.at(-1));
      next = found.kind === 'read' ? found.next : undefined;
      return found;
    },
    () => ({ onsignedout, onforbidden }),
  );

  let phase = $state.raw<Phase>('list');
  let search = $state('');
  let role = $state<Filter['role']>('');
  let chosenState = $state<Filter['state']>('');
  let searchError = $state(false);
  let newRole = $state<Role>('user');
  let sameRole = $state(false);
  let alongTokens = $state(false);
  let alongLinks = $state(false);

  const roles = $derived(ROLES.map((value) => ({ value, label: t(ROLE_TEXTS[value]) })));
  const states = $derived(STATES.map((value) => ({ value, label: t(STATE_TEXTS[value]) })));

  async function show(to: Phase): Promise<void> {
    phase = to;
    await desk.arrive();
  }

  async function find(): Promise<undefined> {
    desk.clear();
    filter = { search: search.trim(), role, state: chosenState };
    starts = [];
    if (await desk.load()) {
      desk.result = () => t('admin.people.found', { count: desk.items?.length ?? 0 });
      finding = false;
      await desk.arrive();
    }
  }

  async function turn(to: readonly string[]): Promise<void> {
    desk.clear();
    starts = to;
    await desk.load();
    await desk.arrive();
  }

  /** Goes back to the list and says there why nothing was changed. */
  async function refuse(
    person: Person,
    answer: Exclude<ChangeResult, { kind: 'done' }>,
    own: Text = () => t('admin.people.ownAccount'),
  ): Promise<void> {
    if (answer.kind === 'last-admin') {
      desk.notice = () => t('admin.people.lastAdmin', { login: person.login });
    } else if (answer.kind === 'own-account') {
      desk.notice = own;
    } else if (answer.kind === 'still-served') {
      // The account is disabled or gone, its sites may not be.
      await desk.load();
      desk.notice = () => t('list.stillServed');
    } else {
      await desk.stop(answer, {});
    }
    await show('list');
  }

  /** Asks the server what the change would end, and then the visitor whether to do it. */
  async function review(change: Change): Promise<undefined> {
    desk.clear();
    const answer = await changePerson(session, change, true);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await show({ kind: 'confirm', change, outcome: answer });
    } else if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again: () => review(change) };
    } else {
      await refuse(change.person, answer);
    }
  }

  function doneText({ person, role: given, state }: Change, outcome?: Outcome): Text {
    const { login: name } = person;
    return () => {
      const done =
        state !== person.state
          ? t(state === 'disabled' ? 'admin.people.disableDone' : 'admin.people.enableDone', {
              login: name,
            })
          : t('admin.people.roleDone', { login: name, role: t(ROLE_TEXTS[given]) });
      const what = outcome === undefined ? undefined : endedText(outcome.ended);
      const ended = what === undefined ? undefined : t('admin.people.ended', { what });
      return [done, ended, toCheckText(outcome?.toCheck ?? [])]
        .filter((text) => text !== undefined)
        .join(' ');
    };
  }

  async function apply(change: Change): Promise<void> {
    const answer = await changePerson(session, change, false);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      desk.result = doneText(change, answer);
      await desk.load();
      await show('list');
    } else if (answer.kind === 'step-up-needed') {
      // The confirmation has run out meanwhile; what would end is asked again after the new one.
      phase = { kind: 'step-up', again: () => review(change) };
    } else if (answer.kind === 'unreachable') {
      await settle(change);
    } else {
      await refuse(change.person, answer);
    }
  }

  /** After a write without an answer: the account itself says whether it was done, whatever the list shows. */
  async function settle(change: Change): Promise<void> {
    const now = await readPerson(session, change.person.login);
    await desk.load();
    if (desk.closed()) {
      return;
    }
    if (now === undefined) {
      desk.notice = () => t('list.lost');
    } else if (now.role === change.role && now.state === change.state) {
      desk.result = doneText(change);
    } else {
      desk.notice = () => t('list.notDone');
    }
    await show('list');
  }

  /** Asks the server what goes with the account, and then the visitor whether to delete it. */
  async function reviewDeletion(person: Person): Promise<undefined> {
    desk.clear();
    const answer = await deletePerson(session, person, true);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await show({ kind: 'delete', person, goes: answer });
    } else {
      await refuseDeletion(person, answer);
    }
  }

  async function refuseDeletion(
    person: Person,
    answer: Exclude<ChangeResult | DeletionResult, { kind: 'done' }>,
  ): Promise<void> {
    if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again: () => reviewDeletion(person) };
    } else if (answer.kind === 'site-files-remain') {
      desk.notice = () => t('admin.people.filesRemain', { login: person.login });
      await show('list');
    } else {
      await refuse(person, answer, () => t('admin.people.deleteOwn'));
    }
  }

  async function remove(person: Person): Promise<void> {
    const answer = await deletePerson(session, person, false);
    if (desk.closed()) {
      return;
    }
    if (answer.kind !== 'done' && answer.kind !== 'unreachable') {
      await refuseDeletion(person, answer);
      return;
    }
    // Without an answer the account itself says whether it is gone.
    const there = answer.kind === 'done' ? false : await isThere(session, person);
    await desk.load();
    if (desk.closed()) {
      return;
    }
    if (there === undefined) {
      desk.notice = () => t('list.lost');
    } else if (there) {
      desk.notice = () => t('list.notDone');
    } else {
      desk.result = () => t('admin.people.deleteDone', { login: person.login });
    }
    await show('list');
  }

  /** Ends every session of a person. Doing it twice harms nothing, so a confirmation goes on with it and asks nothing again. */
  async function signOut(name: string): Promise<undefined> {
    desk.clear();
    const answer = await signOutPerson(session, name, { tokens: alongTokens, links: alongLinks });
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again: () => signOut(name) };
      return;
    }
    if (answer.kind === 'signed-out-person') {
      desk.result = () => signedOutText(name, answer);
    } else if (answer.kind === 'own-account') {
      desk.notice = () => t('admin.people.ownAccount');
    } else {
      await desk.stop(answer, {
        unreachable: () => t('admin.people.signOutLost', { login: name }),
      });
    }
    await show('list');
  }

  /** Gives a person the whole time for a second factor again. Doing it twice harms nothing here either. */
  async function release(name: string): Promise<undefined> {
    desk.clear();
    const answer = await releasePerson(session, name);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again: () => release(name) };
      return;
    }
    if (answer.kind === 'released') {
      desk.result = () => t('admin.people.releaseDone', { login: name });
      await desk.load();
    } else if (answer.kind === 'own-account') {
      desk.notice = () => t('admin.people.ownAccount');
    } else {
      await desk.stop(answer, {
        unreachable: () => t('admin.people.releaseLost', { login: name }),
      });
    }
    await show('list');
  }

  /** Asks the server what restricting the account, or ending that, takes away, and then the visitor whether to do it. */
  async function reviewSignIn(person: Person): Promise<undefined> {
    desk.clear();
    const now = await readSignIn(session, person.login);
    if (desk.closed()) {
      return;
    }
    if (now.kind !== 'read') {
      await refuseSignIn(person, now);
      return;
    }
    if (now.providerOnly !== person.providerOnly) {
      // Somebody else was faster: the button would do the opposite of what it says.
      await refuseSignIn(person, { kind: 'changed' });
      return;
    }
    const { etag } = now;
    const answer = await changeSignIn(
      session,
      person.login,
      { providerOnly: !person.providerOnly, etag },
      true,
    );
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await show({ kind: 'sign-in', person, etag, outcome: answer });
    } else {
      await refuseSignIn(person, answer);
    }
  }

  async function refuseSignIn(
    person: Person,
    answer: Exclude<SignInResult, { kind: 'done' }>,
  ): Promise<void> {
    const { login: name } = person;
    if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again: () => reviewSignIn(person) };
      return;
    }
    if (answer.kind === 'last-admin') {
      desk.notice = () => t('admin.people.keepsAdmin');
    } else if (answer.kind === 'own-account') {
      desk.notice = () => t('admin.people.signInOwn');
    } else if (answer.kind === 'no-linked-provider') {
      desk.notice = () => t('admin.people.notLinked', { login: name });
    } else {
      await desk.stop(answer, {});
    }
    await show('list');
  }

  async function applySignIn(person: Person, etag: string): Promise<void> {
    const { login: name } = person;
    const wanted = !person.providerOnly;
    const answer = await changeSignIn(session, name, { providerOnly: wanted, etag }, false);
    if (desk.closed()) {
      return;
    }
    if (answer.kind !== 'done' && answer.kind !== 'unreachable') {
      await refuseSignIn(person, answer);
      return;
    }
    // Without an answer the account itself says whether it was done.
    const now = answer.kind === 'done' ? undefined : await readSignIn(session, name);
    await desk.load();
    if (desk.closed()) {
      return;
    }
    if (now !== undefined && now.kind !== 'read') {
      desk.notice = () => t('list.lost');
    } else if (now !== undefined && now.providerOnly !== wanted) {
      desk.notice = () => t('list.notDone');
    } else {
      desk.result = () =>
        t(wanted ? 'admin.people.restrictDone' : 'admin.people.liftDone', { login: name });
    }
    await show('list');
  }

  async function openLimits(login: string): Promise<void> {
    desk.clear();
    const answer = await readLimits(session, login);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      await show({ kind: 'limits', login, limits: answer.limits });
    } else {
      await desk.stop(answer, {});
    }
  }

  function question({ person, role: given, state }: Change): string {
    if (state !== person.state) {
      return t(state === 'disabled' ? 'admin.people.askDisable' : 'admin.people.askEnable', {
        login: person.login,
      });
    }
    return t('admin.people.askRole', { login: person.login, role: t(ROLE_TEXTS[given]) });
  }

  function meaning({ person, role: given, state }: Change): string {
    if (state !== person.state) {
      return t(state === 'disabled' ? 'admin.people.disableWhat' : 'admin.people.enableWhat');
    }
    return t(given === 'admin' ? 'admin.people.adminWhat' : 'admin.people.roleWhat');
  }

  function action({ person, state }: Change): string {
    if (state !== person.state) {
      return t(state === 'disabled' ? 'admin.people.disable' : 'admin.people.enable');
    }
    return t('admin.service.changeRole');
  }

  const back = (): void => {
    desk.clear();
    void show('list');
  };
</script>

{#snippet limitsButton(of: string)}
  <Button
    variant="secondary"
    size="sm"
    aria-label={t('admin.limits.of', { login: of })}
    onclick={() => void desk.run(() => openLimits(of))}
  >
    {t('admin.limits.open')}
  </Button>
{/snippet}

<DeskFrame {desk}>
  {#snippet children(items: readonly Person[])}
    {#if phase === 'list'}
      <Step
        {desk}
        title={starts.length === 0
          ? t('admin.people.list')
          : t('admin.people.page', { page: starts.length + 1 })}
      >
        <Finder
          label={t('admin.people.find')}
          filters={[
            [t('admin.people.text'), filter.search],
            [t('admin.service.role'), filter.role === '' ? '' : t(ROLE_TEXTS[filter.role])],
            [t('admin.people.state'), filter.state === '' ? '' : t(STATE_TEXTS[filter.state])],
          ]}
          bind:open={finding}
          check={() => {
            searchError = !isSearch(search.trim());
            return searchError ? 'search' : undefined;
          }}
          send={find}
        >
          <Input
            type="search"
            label={t('admin.people.search')}
            name="search"
            autocomplete="off"
            autocapitalize="none"
            spellcheck="false"
            error={searchError ? t('admin.people.searchLong') : ''}
            oninput={() => {
              searchError = false;
            }}
            bind:value={search}
          />
          <Select
            label={t('admin.service.role')}
            name="role"
            options={[{ value: '', label: t('admin.people.anyRole') }, ...roles]}
            bind:value={role}
          />
          <Select
            label={t('admin.people.state')}
            name="state"
            options={[{ value: '', label: t('admin.people.anyState') }, ...states]}
            bind:value={chosenState}
          />
        </Finder>
        <Table
          stack
          caption={t('admin.people.list')}
          captionHidden
          empty={t('admin.people.none')}
          columns={[
            { key: 'login', label: t('admin.service.login'), rowHeader: true },
            { key: 'email', label: t('admin.people.email') },
            { key: 'role', label: t('admin.service.role') },
            { key: 'state', label: t('admin.people.state') },
            { key: 'factor', label: t('admin.people.factor') },
            { key: 'signIn', label: t('admin.people.signIn') },
            { key: 'created', label: t('list.created') },
            { key: 'id', label: t('list.id') },
            { key: 'person', label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((person) => ({
            login: person.login,
            email: person.email ?? t('admin.people.noEmail'),
            role: person.formerAdmin
              ? t('admin.people.formerRole', { role: t(ROLE_TEXTS[person.role]) })
              : t(ROLE_TEXTS[person.role]),
            state: t(STATE_TEXTS[person.state]),
            factor: factorText(person, new Date()),
            signIn: signInText(person, new Date()),
            created: i18n.date(person.created, { dateStyle: 'medium' }),
            id: String(person.id),
            person,
          }))}
        >
          {#snippet cell({ row, column, value })}
            {#if column.key !== 'person'}
              {value}
            {:else if row.login === login}
              <div class="actions">
                <span>{t('admin.people.self')}</span>
                {@render limitsButton(login)}
              </div>
            {:else}
              {@const person: Person = row.person}
              {@const active = person.state === 'active'}
              <div class="actions">
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('admin.service.roleOf', { login: person.login })}
                  onclick={() => {
                    desk.clear();
                    newRole = person.role;
                    sameRole = false;
                    void show({ kind: 'role', person });
                  }}
                >
                  {t('admin.service.changeRole')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t(active ? 'admin.people.disableOne' : 'admin.people.enableOne', {
                    login: person.login,
                  })}
                  onclick={() =>
                    void desk.run(() =>
                      review({
                        person,
                        role: person.role,
                        state: active ? 'disabled' : 'active',
                      }),
                    )}
                >
                  {t(active ? 'admin.people.disable' : 'admin.people.enable')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('admin.people.signOutOne', { login: person.login })}
                  onclick={() => {
                    desk.clear();
                    alongTokens = false;
                    alongLinks = false;
                    void show({ kind: 'sign-out', login: person.login });
                  }}
                >
                  {t('admin.people.signOut')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('admin.people.deleteOne', { login: person.login })}
                  onclick={() => void desk.run(() => reviewDeletion(person))}
                >
                  {t('admin.people.delete')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t(
                    person.providerOnly ? 'admin.people.liftOne' : 'admin.people.restrictOne',
                    { login: person.login },
                  )}
                  onclick={() => void desk.run(() => reviewSignIn(person))}
                >
                  {t(person.providerOnly ? 'admin.people.lift' : 'admin.people.restrict')}
                </Button>
                {#if person.factorUntil !== undefined}
                  <Button
                    variant="secondary"
                    size="sm"
                    aria-label={t('admin.people.releaseOne', { login: person.login })}
                    onclick={() => {
                      desk.clear();
                      void show({ kind: 'release', login: person.login });
                    }}
                  >
                    {t('admin.people.release')}
                  </Button>
                {/if}
                {@render limitsButton(person.login)}
              </div>
            {/if}
          {/snippet}
        </Table>
        {#if starts.length > 0 || next !== undefined}
          <div class="actions">
            <Button
              variant="secondary"
              disabled={starts.length === 0}
              onclick={() => void desk.run(() => turn(starts.slice(0, -1)))}
            >
              {t('admin.people.previous')}
            </Button>
            <Button
              variant="secondary"
              disabled={next === undefined}
              onclick={() =>
                void desk.run(async () => {
                  if (next !== undefined) {
                    await turn([...starts, next]);
                  }
                })}
            >
              {t('admin.people.next')}
            </Button>
          </div>
        {/if}
      </Step>
    {:else if phase.kind === 'role'}
      {@const { person } = phase}
      <Step {desk} title={t('admin.service.roleOf', { login: person.login })}>
        <p id="{uid}-role">{t('admin.people.roleWhat')}</p>
        <AccountForm
          labelledby="{uid}-role"
          submit={t('admin.people.continue')}
          working={t('factor.working')}
          check={() => {
            sameRole = newRole === person.role;
            return sameRole ? 'new-role' : undefined;
          }}
          send={() => review({ person, role: newRole, state: person.state })}
        >
          <Select
            label={t('admin.people.newRole')}
            name="new-role"
            options={roles}
            error={sameRole ? t('admin.people.sameRole') : ''}
            onchange={() => {
              sameRole = false;
            }}
            bind:value={newRole}
          />
        </AccountForm>
        <div>
          <Button variant="secondary" disabled={desk.working} onclick={back}>
            {t('factor.cancel')}
          </Button>
        </div>
      </Step>
    {:else if phase.kind === 'limits'}
      <LimitsStep
        {desk}
        {session}
        login={phase.login}
        limits={phase.limits}
        onback={() => show('list')}
      />
    {:else if phase.kind === 'step-up'}
      {@const { again } = phase}
      <StepUp
        {session}
        {login}
        notify={(text: Text | undefined) => {
          desk.notice = text;
        }}
        onconfirmed={again}
        onsignedout={async () => {
          onsignedout();
          await Promise.resolve();
        }}
        oncancel={back}
      />
    {:else if phase.kind === 'sign-out'}
      {@const { login: name } = phase}
      <Ask
        {desk}
        title={t('admin.people.askSignOut', { login: name })}
        what={t('admin.people.signOutWhat')}
        action={t('admin.people.signOut')}
        onconfirm={() => signOut(name)}
        oncancel={back}
      >
        <Checkbox
          label={t('admin.people.signOutTokens')}
          hint={t('admin.people.signOutTokensHint')}
          name="revoke-tokens"
          disabled={desk.working}
          bind:checked={alongTokens}
        />
        <Checkbox
          label={t('admin.people.signOutLinks')}
          hint={t('admin.people.signOutLinksHint')}
          name="end-edit-links"
          disabled={desk.working}
          bind:checked={alongLinks}
        />
      </Ask>
    {:else if phase.kind === 'release'}
      {@const { login: name } = phase}
      <Ask
        {desk}
        title={t('admin.people.askRelease', { login: name })}
        what={t('admin.people.releaseWhat')}
        action={t('admin.people.release')}
        danger={false}
        onconfirm={() => release(name)}
        oncancel={back}
      />
    {:else if phase.kind === 'sign-in'}
      {@const { person, etag, outcome } = phase}
      {@const lift = person.providerOnly}
      <Ask
        {desk}
        title={t(lift ? 'admin.people.askLift' : 'admin.people.askRestrict', {
          login: person.login,
        })}
        what={t(lift ? 'admin.people.liftWhat' : 'admin.people.restrictWhat')}
        action={t(lift ? 'admin.people.lift' : 'admin.people.restrict')}
        danger={!lift || outcome.tokens.length > 0}
        onconfirm={() => applySignIn(person, etag)}
        oncancel={back}
      >
        {#each signInWarnings(person, !lift, outcome) as line (line)}
          <p>{line}</p>
        {/each}
        {#if outcome.tokens.length > 0}
          <TokenTable caption={t('admin.people.willGo')} tokens={outcome.tokens} />
        {/if}
      </Ask>
    {:else if phase.kind === 'delete'}
      {@const { person, goes } = phase}
      <Deletion
        {desk}
        {goes}
        warning={t('admin.people.deleteWhat')}
        mail={goes.email === undefined
          ? undefined
          : t('admin.people.deleteMail', { email: goes.email })}
        onconfirm={() => remove(person)}
        oncancel={back}
      />
    {:else}
      {@const { change, outcome } = phase}
      {@const what = endedText(outcome.ended)}
      {@const toCheck = toCheckText(outcome.toCheck)}
      <Ask
        {desk}
        title={question(change)}
        what={meaning(change)}
        action={action(change)}
        danger={change.state === 'disabled' || isDemotion(change)}
        onconfirm={() => apply(change)}
        oncancel={back}
      >
        <p>
          {what === undefined ? t('admin.people.endsNothing') : t('admin.people.ends', { what })}
        </p>
        {#each hostingMovesText(outcome.hosting) as line (line)}
          <p>{line}</p>
        {/each}
        {#if outcome.sites.offline > 0 && change.state === 'disabled'}
          <p>{t('admin.people.sitesOffline', { count: outcome.sites.offline })}</p>
        {/if}
        {#if outcome.sites.online > 0}
          <p>{t('admin.people.sitesOnline', { count: outcome.sites.online })}</p>
        {/if}
        {#if outcome.ended.tokens > 0}
          <p>{t('admin.people.tokensWhat')}</p>
        {/if}
        {#if outcome.tokens.length > 0}
          <TokenTable caption={t('admin.people.willGo')} tokens={outcome.tokens} />
        {/if}
        {#if isDemotion(change)}
          <p>{t('admin.people.hostOnly', { login: change.person.login })}</p>
        {/if}
        {#if toCheck !== undefined}
          <p>{toCheck}</p>
          <p>
            <a href="{ADMIN_PATH}/service-accounts">{t('admin.people.toServices')}</a>
          </p>
        {/if}
      </Ask>
    {/if}
  {/snippet}
</DeskFrame>

<style>
  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-2);
  }
</style>
