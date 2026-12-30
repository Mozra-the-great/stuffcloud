<script lang="ts">
  import { Button, Input, Select, Table } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import { focusField } from '../../account/focus.ts';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import Ask from '../../account/desk/Ask.svelte';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import StepUp from '../../account/second-factor/StepUp.svelte';
  import TokenDesk from '../../account/tokens/TokenDesk.svelte';
  import type { ApiToken } from '../../account/tokens/tokens.ts';
  import TokenTable from '../../account/tokens/TokenTable.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type AdminKey } from '../../i18n/pages/admin.ts';
  import { hostingMovesText, type HostingMoves } from '../hosting-moves.ts';
  import { readLimits, type AccountLimits } from '../limits.ts';
  import LimitsStep from '../limits/LimitsStep.svelte';
  import type { AdminPageProps } from '../pages.ts';
  import { isLogin, isLower, ROLE_TEXTS, ROLES, type Role } from '../resources.ts';
  import {
    deleteServiceAccount,
    putServiceAccount,
    readServiceAccounts,
    type ServiceAccount,
  } from '../service-accounts.ts';
  import { accountTokens } from '../tokens.ts';
  import type { Stranded } from '../zones.ts';
  import BlockedAccount from '../zones/BlockedAccount.svelte';

  /** The accounts of programs: their role, and the tokens they work with. */
  let props: AdminPageProps = $props();
  const { session, login: admin, onsignedout, onforbidden } = $derived(props);

  type Phase =
    | 'list'
    | { readonly kind: 'role' | 'remove' | 'tokens'; readonly account: ServiceAccount }
    | { readonly kind: 'limits'; readonly login: string; readonly limits: AccountLimits }
    /** It has sites, so it is not deleted. */
    | { readonly kind: 'blocked'; readonly login: string; readonly stranded: Stranded }
    /** The session has to be confirmed first; `again` then goes on with what was asked for. */
    | { readonly kind: 'step-up'; readonly again: () => Promise<string | undefined> }
    | {
        readonly kind: 'confirm';
        readonly account: ServiceAccount;
        readonly role: Role;
        readonly tokens: readonly ApiToken[];
        readonly woken: readonly ApiToken[];
        readonly hosting: HostingMoves;
      };

  const uid = $props.id();
  const desk = new Desk<ServiceAccount>(
    () => readServiceAccounts(session),
    () => ({ onsignedout, onforbidden }),
  );

  let box: HTMLElement | undefined = $state();
  let phase = $state.raw<Phase>('list');
  let name = $state('');
  let role = $state<Role>('user');
  /** The role in the form that changes one. */
  let next = $state<Role>('user');
  let sameRole = $state(false);
  let error = $state<AdminKey | undefined>();

  const roles = $derived(ROLES.map((value) => ({ value, label: t(ROLE_TEXTS[value]) })));
  const find = (items: readonly ServiceAccount[], login: string): ServiceAccount | undefined =>
    items.find((one) => one.login === login);

  async function show(to: Phase): Promise<void> {
    phase = to;
    await desk.arrive();
  }

  async function create(): Promise<string | undefined> {
    desk.clear();
    const login = name.trim();
    const answer = await putServiceAccount(session, login, role);
    if (desk.closed()) {
      return undefined;
    }
    if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again: create };
      return undefined;
    }
    // After a confirmation the list and its form come back, with what was typed.
    const confirmed = phase !== 'list';
    phase = 'list';
    await tick();
    if (answer.kind === 'done') {
      name = '';
      desk.result = () => t('admin.service.created', { login });
      await desk.load();
      if (confirmed) {
        await desk.arrive();
      }
      return undefined;
    }
    if (answer.kind === 'changed' || answer.kind === 'conflict') {
      error = answer.kind === 'changed' ? 'admin.service.taken' : 'admin.service.person';
      return 'login';
    }
    await desk.stop(
      answer,
      {},
      // One of this name that was there before is not the new one.
      (before, now) => () =>
        find(now, login) === undefined || find(before, login) !== undefined
          ? t('list.notDone')
          : t('admin.service.created', { login }),
    );
    if (confirmed) {
      await desk.arrive();
    }
    return undefined;
  }

  /** Asks the server which tokens the new role would revoke or wake up, and then the visitor. */
  async function review(account: ServiceAccount): Promise<undefined> {
    desk.clear();
    const wanted = next;
    const answer = await putServiceAccount(session, account.login, wanted, account, true);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      const { tokens, woken, hosting } = answer;
      await show({ kind: 'confirm', account, role: wanted, tokens, woken, hosting });
    } else if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again: () => review(account) };
    } else {
      await desk.stop(answer, {});
      await show('list');
    }
  }

  async function changeRole(account: ServiceAccount, wanted: Role): Promise<void> {
    const { login } = account;
    const answer = await putServiceAccount(session, login, wanted, account);
    const done = (): string => t('admin.service.changed', { login });
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'step-up-needed') {
      // The confirmation has run out meanwhile; which tokens are concerned is asked again after the new one.
      phase = { kind: 'step-up', again: () => review(account) };
      return;
    }
    if (answer.kind === 'done') {
      desk.result = done;
      await desk.load();
    } else {
      await desk.stop(
        answer,
        {},
        (_before, now) => () => (find(now, login)?.role === wanted ? done() : t('list.notDone')),
      );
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

  /** Deletes the account; `dryRun` only asks the server whether sites are in the way, and then the visitor. */
  async function remove(account: ServiceAccount, dryRun: boolean): Promise<void> {
    const { login } = account;
    const answer = await deleteServiceAccount(session, account, dryRun);
    const done = (): string => t('admin.service.deleted', { login });
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'stranded') {
      await show({ kind: 'blocked', login, stranded: answer });
    } else if (answer.kind === 'site-files-remain') {
      desk.notice = () => t('admin.people.filesRemain', { login });
      await show('list');
    } else if (answer.kind !== 'done') {
      await desk.stop(
        answer,
        {},
        dryRun
          ? undefined
          : (_before, now) => () => (find(now, login) === undefined ? done() : t('list.notDone')),
      );
      await show('list');
    } else if (dryRun) {
      await show({ kind: 'remove', account });
    } else {
      desk.result = done;
      await desk.load();
      await show('list');
    }
  }
</script>

{#snippet back(label: string)}
  <div>
    <Button
      variant="secondary"
      disabled={desk.working}
      onclick={() => {
        desk.clear();
        void show('list');
      }}
    >
      {label}
    </Button>
  </div>
{/snippet}

<DeskFrame {desk}>
  {#snippet children(items: readonly ServiceAccount[])}
    {#if phase === 'list'}
      <Step {desk} title={t('admin.service.list')}>
        <Table
          stack
          caption={t('admin.service.list')}
          captionHidden
          empty={t('admin.service.none')}
          columns={[
            { key: 'login', label: t('admin.service.login'), rowHeader: true },
            { key: 'role', label: t('admin.service.role') },
            { key: 'created', label: t('list.created') },
            { key: 'id', label: t('list.id') },
            { key: 'account', label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((account) => ({
            login: account.login,
            role: t(ROLE_TEXTS[account.role]),
            created: i18n.date(account.created, { dateStyle: 'medium' }),
            id: String(account.id),
            account,
          }))}
        >
          {#snippet cell({ row, column, value })}
            {#if column.key === 'account'}
              {@const account: ServiceAccount = row.account}
              <div class="actions">
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('admin.service.tokensOf', { login: account.login })}
                  onclick={() => {
                    desk.clear();
                    void show({ kind: 'tokens', account });
                  }}
                >
                  {t('admin.service.tokens')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('admin.service.roleOf', { login: account.login })}
                  onclick={() => {
                    desk.clear();
                    next = account.role;
                    sameRole = false;
                    void show({ kind: 'role', account });
                  }}
                >
                  {t('admin.service.changeRole')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('admin.limits.of', { login: account.login })}
                  onclick={() => void desk.run(() => openLimits(account.login))}
                >
                  {t('admin.limits.open')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={desk.working}
                  aria-label={t('admin.service.deleteOne', { login: account.login })}
                  onclick={() => {
                    desk.clear();
                    void desk.run(() => remove(account, true));
                  }}
                >
                  {t('admin.service.delete')}
                </Button>
              </div>
            {:else}
              {value}
            {/if}
          {/snippet}
        </Table>
        <h2 id="{uid}-new">{t('admin.service.new')}</h2>
        <div bind:this={box}>
          <AccountForm
            labelledby="{uid}-new"
            submit={t('admin.service.create')}
            working={t('factor.working')}
            check={() => {
              error = isLogin(name.trim()) ? undefined : 'admin.service.invalid';
              return error === undefined ? undefined : 'login';
            }}
            send={create}
          >
            <Input
              keepHint
              label={t('admin.service.login')}
              hint={t('admin.service.loginHint')}
              name="login"
              autocomplete="off"
              autocapitalize="none"
              spellcheck="false"
              error={error === undefined ? '' : t(error)}
              oninput={() => {
                error = undefined;
              }}
              bind:value={name}
            />
            <Select
              label={t('admin.service.role')}
              hint={t('admin.service.roleHint')}
              name="role"
              options={roles}
              bind:value={role}
            />
          </AccountForm>
        </div>
      </Step>
    {:else if phase.kind === 'role'}
      {@const { account } = phase}
      <Step {desk} title={t('admin.service.roleOf', { login: account.login })}>
        <p id="{uid}-role">{t('admin.service.roleWhat')}</p>
        <AccountForm
          labelledby="{uid}-role"
          submit={t('admin.people.continue')}
          working={t('factor.working')}
          check={() => {
            sameRole = next === account.role;
            return sameRole ? 'next' : undefined;
          }}
          send={() => review(account)}
        >
          <Select
            label={t('admin.people.newRole')}
            name="next"
            options={roles}
            error={sameRole ? t('admin.people.sameRole') : ''}
            onchange={() => {
              sameRole = false;
            }}
            bind:value={next}
          />
        </AccountForm>
        {@render back(t('factor.cancel'))}
      </Step>
    {:else if phase.kind === 'confirm'}
      {@const { account, role: wanted, tokens, woken, hosting } = phase}
      {@const lower = isLower(account.role, wanted)}
      <Ask
        {desk}
        title={t('admin.service.askRole', { login: account.login, role: t(ROLE_TEXTS[wanted]) })}
        what={t(lower ? 'admin.service.ownTokens' : 'admin.service.roleHint')}
        action={t('admin.service.changeRole')}
        danger={lower}
        onconfirm={() => changeRole(account, wanted)}
        oncancel={() => void show('list')}
      >
        {#each hostingMovesText(hosting) as line (line)}
          <p>{line}</p>
        {/each}
        {#if tokens.length > 0}
          <TokenTable caption={t('admin.people.willGo')} {tokens} />
        {/if}
        {#if woken.length > 0}
          <TokenTable caption={t('admin.service.woken')} tokens={woken} />
        {/if}
      </Ask>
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
        login={admin}
        notify={(next: (() => string) | undefined) => {
          desk.notice = next;
        }}
        onconfirmed={async () => {
          const wrong = await again();
          if (wrong !== undefined) {
            focusField(box, wrong);
          }
        }}
        onsignedout={async () => {
          onsignedout();
          await tick();
        }}
        oncancel={() => {
          desk.clear();
          void show('list');
        }}
      />
    {:else if phase.kind === 'remove'}
      {@const { account } = phase}
      <Ask
        {desk}
        title={t('admin.service.ask', { login: account.login })}
        what={t('admin.service.askWhat')}
        action={t('admin.service.delete')}
        onconfirm={() => remove(account, false)}
        oncancel={() => void show('list')}
      />
    {:else if phase.kind === 'blocked'}
      {@const { login, stranded } = phase}
      <BlockedAccount
        {desk}
        {login}
        {stranded}
        onback={() => {
          desk.clear();
          void show('list');
        }}
      />
    {:else}
      <TokenDesk {...props} api={accountTokens(phase.account.login)} owner={phase.account.login} />
      {@render back(t('admin.service.back'))}
    {/if}
  {/snippet}
</DeskFrame>

<style>
  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-2);
  }
</style>
