<script lang="ts">
  import { Button, toast } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import { focusField } from '../account/focus.ts';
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
  import { emptyFields, formErrors, scopesOf } from './token-form.ts';
  import {
    changeToken,
    createToken,
    expiryOf,
    readTokens,
    type ApiToken,
    type TokenAction,
    type TokenDone,
  } from './tokens.ts';
  import TokenForm from './TokenForm.svelte';
  import TokenTable from './TokenTable.svelte';

  /**
   * The API tokens of all accounts, which can be revoked, or those of one service account (`owner`), which can
   * be created and rotated as well: the server makes no token for the account of a person here.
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
  let box: HTMLElement | undefined = $state();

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
          {#if owner !== undefined}
            {@const account = owner}
            <h2 id="{uid}-new">{t('admin.token.new')}</h2>
            <TokenForm
              labelledby="{uid}-new"
              bind:fields
              bind:errors
              send={() => create(account)}
            />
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
