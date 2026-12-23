<script lang="ts">
  import { Button, Select, Table, toast } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import { focusField } from '../account/focus.ts';
  import AccountForm from '../account/pages/AccountForm.svelte';
  import StepUp from '../account/second-factor/StepUp.svelte';
  import { t } from '../i18n/pages/admin.ts';
  import Ask from './Ask.svelte';
  import { Desk } from './desk.svelte.ts';
  import DeskFrame from './DeskFrame.svelte';
  import type { FieldErrors } from './groups.ts';
  import Once from './Once.svelte';
  import type { AdminPageProps } from './pages.ts';
  import type { Stop } from './resources.ts';
  import Step from './Step.svelte';
  import { changeOf, emptyFields, endText, fieldsOf, formErrors, scopesOf } from './token-form.ts';
  import {
    changeToken,
    createToken,
    expiryOf,
    isAs,
    readTokens,
    revokeAllTokens,
    updateToken,
    type ApiToken,
    type TokenAction,
    type TokenDone,
    type TokenDraft,
  } from './tokens.ts';
  import TokenForm from './TokenForm.svelte';
  import TokenTable from './TokenTable.svelte';

  /**
   * The API tokens of all accounts, which can be revoked, or those of one service account (`owner`), which can
   * be created, changed and rotated as well: the server does that for no person's account here.
   */
  interface Props extends AdminPageProps {
    owner?: string;
  }

  let { session, login, onsignedout, onforbidden, owner }: Props = $props();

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
  const desk = new Desk<ApiToken>(
    () => readTokens(session, owner),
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
      toast.warn(t('admin.once.left'), { duration: 0 });
    } else {
      await show({ kind: 'secret', name, secret, cascaded });
    }
    return true;
  }

  async function create(account: string): Promise<string | undefined> {
    desk.clear();
    const { name, days } = fields;
    const expires = expiryOf(days, new Date());
    const answer = await createToken(session, account, {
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
        ? { name: () => t('admin.token.taken') }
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
      { limit: () => t('admin.token.limit') },
      // One of this name that was there before is not the new one.
      (before, now) => () =>
        now.some((one) => one.name === name) && before.every((one) => one.name !== name)
          ? t('admin.token.lostNew', { name })
          : t('admin.list.notDone'),
    );
    return undefined;
  }

  /** Asks what would happen first: other tokens may go with this one. */
  async function ask(action: TokenAction, token: ApiToken): Promise<undefined> {
    desk.clear();
    const answer = await changeToken(session, action, token, true);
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
    const answer = await changeToken(session, action, token, false);
    const { name } = token;
    if (answer.kind === 'done') {
      if ((await reveal(name, answer)) || desk.closed()) {
        return;
      }
      desk.result = () => t('admin.token.revoked', { name });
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
      { fields: () => t('admin.token.stale') },
      (_before, now) => () => {
        const found = now.find((one) => same(one, token));
        if (found === undefined) {
          return t('admin.token.revoked', { name });
        }
        return found.prefix === token.prefix
          ? t('admin.list.notDone')
          : t('admin.token.lostRotated', { name });
      },
    );
  }

  /** Asks what a change of the token would revoke. The field to go on in, when the server does not take one. */
  async function review(token: ApiToken): Promise<string | undefined> {
    desk.clear();
    const draft = changeOf(edited, token, new Date());
    const answer = await updateToken(session, token, draft, true);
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
    const answer = await updateToken(session, token, draft, false);
    const { name } = token;
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      desk.result = () => t('admin.token.changed', { name });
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
          return t('admin.token.changed', { name });
        }
        return t(found?.etag === token.etag ? 'admin.list.notDone' : 'admin.list.changed');
      },
    );
  }

  /** Asks which tokens of the account, and made by them, there are. */
  async function askAll(login: string): Promise<undefined> {
    desk.clear();
    const answer = await revokeAllTokens(session, login, true);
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
    const answer = await revokeAllTokens(session, login, false);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      const count = answer.tokens.length;
      desk.result = () => t('admin.token.allRevoked', { count });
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
        return left > 0 ? t('admin.list.notDone') : t('admin.token.allRevoked', { count });
      },
    );
  }
</script>

{#snippet cascade(tokens: readonly ApiToken[], caption: string)}
  {#if tokens.length > 0}
    <TokenTable {caption} {tokens} />
  {/if}
{/snippet}

<div bind:this={box}>
  <DeskFrame {desk}>
    {#snippet children(items: readonly ApiToken[])}
      {#if phase === 'list'}
        <Step
          {desk}
          title={owner === undefined
            ? t('admin.token.list')
            : t('admin.token.listOf', { login: owner })}
        >
          <TokenTable caption={t('admin.token.list')} captionHidden tokens={items}>
            {#snippet actions(token: ApiToken)}
              <div class="actions">
                {#if owner !== undefined}
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t('admin.token.changeOne', { name: token.name })}
                    onclick={() => {
                      desk.clear();
                      edited = fieldsOf(token);
                      editErrors = {};
                      void show({ kind: 'edit', token });
                    }}
                  >
                    {t('admin.token.change')}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={desk.working}
                    aria-label={t('admin.token.rotateOne', { name: token.name })}
                    onclick={() => void desk.run(() => ask('rotate', token))}
                  >
                    {t('admin.token.rotate')}
                  </Button>
                {/if}
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={desk.working}
                  aria-label={t('admin.token.revokeOne', { name: token.name, login: token.owner })}
                  onclick={() => void desk.run(() => ask('revoke', token))}
                >
                  {t('admin.token.revoke')}
                </Button>
              </div>
            {/snippet}
          </TokenTable>
          {#if items.length > 0}
            {#if owner === undefined}
              <h2 id="{uid}-all">{t('admin.token.revokeAllOf')}</h2>
              <AccountForm
                labelledby="{uid}-all"
                submit={t('admin.people.continue')}
                working={t('factor.working')}
                check={() => undefined}
                send={() => askAll(chosen(items))}
              >
                <Select
                  label={t('admin.token.owner')}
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
                  {t('admin.token.revokeAll')}
                </Button>
              </div>
            {/if}
          {/if}
          {#if owner !== undefined}
            {@const login = owner}
            <h2 id="{uid}-new">{t('admin.token.new')}</h2>
            <TokenForm labelledby="{uid}-new" bind:fields bind:errors send={() => create(login)} />
          {/if}
        </Step>
      {:else if phase.kind === 'ask'}
        {@const { action, token, cascaded } = phase}
        <Ask
          {desk}
          title={t(action === 'revoke' ? 'admin.token.askRevoke' : 'admin.token.askRotate', {
            name: token.name,
            login: token.owner,
          })}
          what={t(action === 'revoke' ? 'admin.token.revokeWhat' : 'admin.token.rotateWhat')}
          action={t(action === 'revoke' ? 'admin.token.revoke' : 'admin.token.rotate')}
          onconfirm={() => change(action, token)}
          oncancel={() => void show('list')}
        >
          {@render cascade(cascaded, t('admin.token.willGo'))}
        </Ask>
      {:else if phase.kind === 'edit'}
        {@const { token } = phase}
        <Step {desk} title={t('admin.token.changeOf', { name: token.name, login: token.owner })}>
          <p id="{uid}-edit">{t('admin.token.scopesHint')}</p>
          <TokenForm
            labelledby="{uid}-edit"
            {token}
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
          title={t('admin.token.askChange', { name: token.name, login: token.owner })}
          what={t('admin.token.changeWhat')}
          action={t('admin.token.change')}
          danger={cascaded.length > 0}
          onconfirm={() => update(token, draft)}
          oncancel={() => void show('list')}
        >
          <Table
            stack
            caption={t('admin.token.askChange', { name: token.name, login: token.owner })}
            captionHidden
            columns={[
              { key: 'name', label: t('admin.field'), rowHeader: true },
              { key: 'before', label: t('admin.token.before') },
              { key: 'after', label: t('admin.token.after') },
            ]}
            rows={[
              {
                name: t('admin.token.scopes'),
                before: token.scopes.join(', '),
                after: draft.scopes.join(', '),
              },
              {
                name: t('admin.list.expires'),
                before: endText(token.expires),
                after: endText(draft.expires),
              },
            ]}
          />
          {@render cascade(cascaded, t('admin.token.narrowed'))}
        </Ask>
      {:else if phase.kind === 'ask-all'}
        {@const { account: login, tokens } = phase}
        <Ask
          {desk}
          title={t('admin.token.askAll', { login })}
          what={t('admin.token.allWhat')}
          action={t('admin.token.revokeAll')}
          onconfirm={() => revokeAll(login)}
          oncancel={() => void show('list')}
        >
          {@render cascade(tokens, t('admin.token.allGo'))}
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
          title={t('admin.token.ready', { name: phase.name })}
          what={t('admin.token.readyWhat')}
          value={phase.secret}
          copy={t('admin.once.copySecret')}
          name={t('admin.once.secret')}
          ondone={() => {
            void show('list');
            void desk.load();
          }}
        >
          {@render cascade(phase.cascaded, t('admin.token.gone'))}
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
