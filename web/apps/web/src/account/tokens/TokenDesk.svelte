<script lang="ts">
  import { Button, Select, Table, toast } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import { focusField } from '../focus.ts';
  import type { Profile } from '../offers.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import StepUp from '../second-factor/StepUp.svelte';
  import type { SessionStore } from '../session.ts';
  import { t } from '../../i18n/pages/tokens.ts';
  import Ask from '../desk/Ask.svelte';
  import { Desk, type Exits } from '../desk/desk.svelte.ts';
  import DeskFrame from '../desk/DeskFrame.svelte';
  import type { FieldErrors, Stop } from '../desk/lists.ts';
  import Once from '../desk/Once.svelte';
  import Step from '../desk/Step.svelte';
  import {
    changeOf,
    emptyFields,
    endText,
    fieldsOf,
    formErrors,
    rightsText,
    scopesOf,
  } from './token-form.ts';
  import {
    changeToken,
    createToken,
    expiryOf,
    isAs,
    readTokens,
    revokeAllTokens,
    updateToken,
    type ApiToken,
    type TokenApi,
    type TokenAction,
    type TokenDone,
    type TokenDraft,
  } from './tokens.ts';
  import TokenForm from './TokenForm.svelte';
  import TokenTable from './TokenTable.svelte';

  /**
   * The API tokens of all accounts, which can be revoked, or those of one account (`owner`), which can be
   * created, changed and rotated as well: the own ones, or those of a service account in the admin area.
   */
  interface Props extends Exits {
    session: SessionStore;
    api: TokenApi;
    /** Whose password a step-up asks for. */
    login: string;
    owner?: string;
    /** The role of the account the tokens belong to, where it is known. */
    role?: Profile['role'];
  }

  let { session, api, login, onsignedout, onforbidden, owner, role }: Props = $props();

  type Phase =
    | 'list'
    | {
        readonly kind: 'ask';
        readonly action: TokenAction;
        readonly token: ApiToken;
        readonly cascaded: readonly ApiToken[];
      }
    | { readonly kind: 'edit'; readonly token: ApiToken }
    | {
        readonly kind: 'ask-change';
        readonly token: ApiToken;
        readonly draft: Omit<TokenDraft, 'name'>;
        readonly cascaded: readonly ApiToken[];
      }
    | {
        readonly kind: 'ask-all';
        readonly account: string;
        readonly tokens: readonly ApiToken[];
      }
    /** The password is asked for; then it goes on with `again`. */
    | { readonly kind: 'step-up'; readonly again: () => Promise<string | undefined> }
    | {
        readonly kind: 'secret';
        readonly name: string;
        readonly secret: string;
        readonly cascaded: readonly ApiToken[];
      };

  const uid = $props.id();
  /** The visitor's own tokens: then nothing has to say whose they are. */
  const own = $derived(owner === login);
  const nameOf = (token: ApiToken): string =>
    own ? token.name : t('token.of', { name: token.name, login: token.owner });
  const desk = new Desk<ApiToken>(
    () => readTokens(session, api),
    () => ({ onsignedout, onforbidden }),
  );

  let phase = $state.raw<Phase>('list');
  let fields = $state(emptyFields());
  let errors = $state.raw<FieldErrors>({});
  /** The form of the token that is changed; the one of a new token keeps what was typed. */
  let edited = $state(emptyFields());
  let editErrors = $state.raw<FieldErrors>({});
  /** Whose tokens are all to be revoked. */
  let account = $state('');
  let box: HTMLElement | undefined = $state();

  const owners = (items: readonly ApiToken[]): readonly string[] => [
    ...new Set(items.map((token) => token.owner)),
  ];
  /** The account that is chosen; one whose tokens are gone cannot be chosen any more. */
  const chosen = (items: readonly ApiToken[]): string => {
    const all = owners(items);
    return all.includes(account) ? account : (all[0] ?? '');
  };

  const same = (one: ApiToken, other: ApiToken): boolean =>
    one.owner === other.owner && one.name === other.name;

  async function show(next: Phase): Promise<void> {
    phase = next;
    await desk.arrive();
  }

  /** A write that changed nothing, as far as the page knows; back to the list. */
  async function stopped(
    answer: Stop,
    again: () => Promise<string | undefined>,
    ...more: Parameters<typeof desk.stop> extends [Stop, ...infer Rest] ? Rest : never
  ): Promise<void> {
    if (answer.kind === 'step-up-needed') {
      phase = { kind: 'step-up', again };
      return;
    }
    await desk.stop(answer, ...more);
    if (phase !== 'list') {
      await show('list');
    }
  }

  /** The secret of an answer, the one time it is there; whether there was one. */
  async function reveal(name: string, { secret, cascaded }: TokenDone): Promise<boolean> {
    if (secret === undefined) {
      return false;
    }
    if (desk.closed()) {
      toast.warn(t('once.left'), { duration: 0 });
    } else {
      await show({ kind: 'secret', name, secret, cascaded });
    }
    return true;
  }

  async function create(account: string): Promise<string | undefined> {
    desk.clear();
    const { name, days } = fields;
    const expires = expiryOf(days, new Date());
    const answer = await createToken(session, api, account, {
      name,
      scopes: scopesOf(fields),
      expires: expires === false ? undefined : expires,
    });
    if (answer.kind === 'done') {
      if (await reveal(name, answer)) {
        fields = emptyFields();
      } else {
        await desk.stop({ kind: 'refused' }, {});
      }
      return undefined;
    }
    if (desk.closed()) {
      return undefined;
    }
    const wrong: FieldErrors | undefined =
      answer.kind === 'changed'
        ? { name: () => t('token.taken') }
        : answer.kind === 'fields'
          ? formErrors(fields, answer.fields)
          : undefined;
    if (wrong !== undefined) {
      phase = 'list';
      errors = wrong;
      await tick();
      return Object.keys(wrong)[0];
    }
    await stopped(
      answer,
      () => create(account),
      { limit: () => t('token.limit') },
      // One of this name that was there before is not the new one.
      (before, now) => () =>
        now.some((one) => one.name === name) && before.every((one) => one.name !== name)
          ? t('token.lostNew', { name })
          : t('list.notDone'),
    );
    return undefined;
  }

  /** Asks what would happen first: other tokens may go with this one. */
  async function ask(action: TokenAction, token: ApiToken): Promise<undefined> {
    desk.clear();
    const answer = await changeToken(session, api, action, token, true);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await show({ kind: 'ask', action, token, cascaded: answer.cascaded });
    } else {
      await stopped(answer, () => ask(action, token), {});
    }
  }

  async function change(action: TokenAction, token: ApiToken): Promise<undefined> {
    desk.clear();
    const answer = await changeToken(session, api, action, token, false);
    const { name } = token;
    if (answer.kind === 'done') {
      if ((await reveal(name, answer)) || desk.closed()) {
        return;
      }
      desk.result = () => t('token.revoked', { name });
      await desk.load();
      await show('list');
      return;
    }
    if (desk.closed()) {
      return;
    }
    await stopped(
      answer,
      () => change(action, token),
      { fields: () => t('token.stale') },
      (_before, now) => () => {
        const found = now.find((one) => same(one, token));
        if (found === undefined) {
          return t('token.revoked', { name });
        }
        return found.prefix === token.prefix ? t('list.notDone') : t('token.lostRotated', { name });
      },
    );
  }

  /** Asks what a change of the token would revoke. The field to go on in, when the server does not take one. */
  async function review(token: ApiToken): Promise<string | undefined> {
    desk.clear();
    const draft = changeOf(edited, token, new Date());
    const answer = await updateToken(session, api, token, draft, true);
    if (desk.closed()) {
      return undefined;
    }
    if (answer.kind === 'done') {
      await show({ kind: 'ask-change', token, draft, cascaded: answer.cascaded });
      return undefined;
    }
    const wrong = answer.kind === 'fields' ? formErrors(edited, answer.fields) : undefined;
    if (wrong === undefined) {
      await stopped(answer, () => review(token), {});
      return undefined;
    }
    phase = { kind: 'edit', token };
    editErrors = wrong;
    await tick();
    const [name] = Object.keys(wrong);
    // An expiry that stays has no field of its own.
    return name === 'expires_at' && edited.expiry === 'keep' ? 'expiry' : name;
  }

  async function update(token: ApiToken, draft: Omit<TokenDraft, 'name'>): Promise<undefined> {
    desk.clear();
    const answer = await updateToken(session, api, token, draft, false);
    const { name } = token;
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      desk.result = () => t('token.changed', { name });
      await desk.load();
      await show('list');
      return;
    }
    await stopped(
      answer,
      () => update(token, draft),
      {},
      (_before, now) => () => {
        const found = now.find((one) => same(one, token));
        if (found !== undefined && isAs(found, draft)) {
          return t('token.changed', { name });
        }
        return t(found?.etag === token.etag ? 'list.notDone' : 'list.changed');
      },
    );
  }

  /** Asks which tokens of the account, and made by them, there are. */
  async function askAll(login: string): Promise<undefined> {
    desk.clear();
    const answer = await revokeAllTokens(session, api, login, true);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await show({ kind: 'ask-all', account: login, tokens: answer.tokens });
    } else {
      await stopped(answer, () => askAll(login), {});
    }
  }

  async function revokeAll(login: string): Promise<undefined> {
    const answer = await revokeAllTokens(session, api, login, false);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      const count = answer.tokens.length;
      desk.result = () => t('token.allRevoked', { count });
      await desk.load();
      await show('list');
      return;
    }
    await stopped(
      answer,
      () => revokeAll(login),
      {},
      (before, now) => () => {
        const left = now.filter((one) => one.owner === login).length;
        const count = before.length - now.length;
        return left > 0 ? t('list.notDone') : t('token.allRevoked', { count });
      },
    );
  }
</script>

{#snippet cascade(tokens: readonly ApiToken[], caption: string)}
  {#if tokens.length > 0}
    <TokenTable {caption} {tokens} login={own ? login : undefined} />
  {/if}
{/snippet}

<div bind:this={box}>
  <DeskFrame {desk}>
    {#snippet children(items: readonly ApiToken[])}
      {#if phase === 'list'}
        <Step
          {desk}
          title={owner === undefined
            ? t('token.list')
            : own
              ? t('token.mine')
              : t('token.listOf', { login: owner })}
        >
          {#if own && items.length > 0}
            <p>{t('token.unknown')}</p>
          {/if}
          <TokenTable
            caption={t('token.list')}
            captionHidden
            tokens={items}
            login={own ? login : undefined}
          >
            {#snippet actions(token: ApiToken)}
              <div class="actions">
                {#if owner !== undefined}
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t('token.changeOne', { name: token.name })}
                    onclick={() => {
                      desk.clear();
                      edited = fieldsOf(token);
                      editErrors = {};
                      void show({ kind: 'edit', token });
                    }}
                  >
                    {t('token.change')}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t('token.rotateOne', { name: token.name })}
                    onclick={() => void desk.run(() => ask('rotate', token))}
                  >
                    {t('token.rotate')}
                  </Button>
                {/if}
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={desk.working}
                  aria-label={t('token.revokeOne', { token: nameOf(token) })}
                  onclick={() => void desk.run(() => ask('revoke', token))}
                >
                  {t('token.revoke')}
                </Button>
              </div>
            {/snippet}
          </TokenTable>
          {#if items.length > 0}
            {#if owner === undefined}
              <h2 id="{uid}-all">{t('token.revokeAllOf')}</h2>
              <AccountForm
                labelledby="{uid}-all"
                submit={t('token.continue')}
                working={t('factor.working')}
                check={() => undefined}
                send={() => askAll(chosen(items))}
              >
                <Select
                  label={t('token.owner')}
                  name="account"
                  options={owners(items).map((login) => ({ value: login, label: login }))}
                  bind:value={() => chosen(items), (login: string) => (account = login)}
                />
              </AccountForm>
            {:else}
              {@const login = owner}
              <div>
                <Button
                  variant="secondary"
                  disabled={desk.working}
                  onclick={() => void desk.run(() => askAll(login))}
                >
                  {t('token.revokeAll')}
                </Button>
              </div>
            {/if}
          {/if}
          {#if owner !== undefined}
            {@const login = owner}
            <h2 id="{uid}-new">{t('token.new')}</h2>
            <TokenForm
              labelledby="{uid}-new"
              bind:fields
              bind:errors
              {role}
              send={() => create(login)}
            />
          {/if}
        </Step>
      {:else if phase.kind === 'ask'}
        {@const { action, token, cascaded } = phase}
        <Ask
          {desk}
          title={t(action === 'revoke' ? 'token.askRevoke' : 'token.askRotate', {
            token: nameOf(token),
          })}
          what={t(action === 'revoke' ? 'token.revokeWhat' : 'token.rotateWhat')}
          action={t(action === 'revoke' ? 'token.revoke' : 'token.rotate')}
          onconfirm={() => change(action, token)}
          oncancel={() => void show('list')}
        >
          {@render cascade(cascaded, t('token.willGo'))}
        </Ask>
      {:else if phase.kind === 'edit'}
        {@const { token } = phase}
        <Step {desk} title={t('token.changeOf', { token: nameOf(token) })}>
          <p id="{uid}-edit">{t('token.changeHint')}</p>
          <TokenForm
            labelledby="{uid}-edit"
            {token}
            {role}
            bind:fields={edited}
            bind:errors={editErrors}
            send={() => review(token)}
          />
          <div>
            <Button
              variant="secondary"
              onclick={() => {
                desk.clear();
                void show('list');
              }}
            >
              {t('factor.cancel')}
            </Button>
          </div>
        </Step>
      {:else if phase.kind === 'ask-change'}
        {@const { token, draft, cascaded } = phase}
        <Ask
          {desk}
          title={t('token.askChange', { token: nameOf(token) })}
          what={t('token.changeWhat')}
          action={t('token.change')}
          danger={cascaded.length > 0}
          onconfirm={() => update(token, draft)}
          oncancel={() => void show('list')}
        >
          <Table
            stack
            caption={t('token.askChange', { token: nameOf(token) })}
            captionHidden
            columns={[
              { key: 'name', label: t('token.field'), rowHeader: true },
              { key: 'before', label: t('token.before') },
              { key: 'after', label: t('token.after') },
            ]}
            rows={[
              {
                name: t('token.scopes'),
                before: rightsText(token.scopes),
                after: rightsText(draft.scopes),
              },
              {
                name: t('list.expires'),
                before: endText(token.expires),
                after: endText(draft.expires),
              },
            ]}
          />
          {@render cascade(cascaded, t('token.narrowed'))}
        </Ask>
      {:else if phase.kind === 'ask-all'}
        {@const { account, tokens } = phase}
        <Ask
          {desk}
          title={own ? t('token.askAllMine') : t('token.askAll', { login: account })}
          what={t('token.allWhat')}
          action={t('token.revokeAll')}
          onconfirm={() => revokeAll(account)}
          oncancel={() => void show('list')}
        >
          {@render cascade(tokens, t('token.allGo'))}
        </Ask>
      {:else if phase.kind === 'step-up'}
        {@const { again } = phase}
        <StepUp
          {session}
          {login}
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
      {:else}
        <Once
          {desk}
          title={t('token.ready', { name: phase.name })}
          what={t('token.readyWhat')}
          value={phase.secret}
          copy={t('once.copySecret')}
          name={t('once.secret')}
          ondone={() => {
            void show('list');
            void desk.load();
          }}
        >
          {@render cascade(phase.cascaded, t('token.gone'))}
        </Once>
      {/if}
    {/snippet}
  </DeskFrame>
</div>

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
