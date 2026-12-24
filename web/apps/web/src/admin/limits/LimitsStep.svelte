<script lang="ts" generics="Item">
  import { Button, Input, RadioGroup } from '@mozra-the-great/kern';
  import type { Desk, Text } from '../../account/desk/desk.svelte.ts';
  import Step from '../../account/desk/Step.svelte';
  import AccountForm from '../../account/pages/AccountForm.svelte';
  import type { SessionStore } from '../../account/session.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import { MAX_SITES } from '../groups.ts';
  import { putLimits, readLimits, sitesTyped, type AccountLimits } from '../limits.ts';

  /** The limits of one account: what it has, and a number of its own or the one of every account. */
  interface Props {
    desk: Desk<Item>;
    session: SessionStore;
    /** Whose limits these are. */
    login: string;
    limits: AccountLimits;
    /** Shows the list again; what became of it is said there. */
    onback: () => Promise<void>;
  }

  let { desk, session, login, limits, onback }: Props = $props();

  const uid = $props.id();
  // svelte-ignore state_referenced_locally
  let mode = $state<'instance' | 'own'>(limits.sites === null ? 'instance' : 'own');
  // svelte-ignore state_referenced_locally
  let typed = $state(String(limits.most));
  let wrong = $state(false);

  function doneText(sites: number | null): Text {
    // The text outlives this step, and its props with it.
    const name = login;
    return () =>
      sites === null
        ? t('admin.limits.doneInstance', { login: name })
        : t('admin.limits.done', { login: name, count: sites });
  }

  async function save(): Promise<undefined> {
    desk.clear();
    const sites = mode === 'own' ? (sitesTyped(typed) ?? null) : null;
    const answer = await putLimits(session, login, sites, limits);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      desk.result = doneText(sites);
    } else if (answer.kind === 'unreachable') {
      // The limits themselves say whether it was done.
      const now = await readLimits(session, login);
      if (now.kind !== 'read') {
        desk.notice = () => t('list.lost');
      } else if (now.limits.sites === sites) {
        desk.result = doneText(sites);
      } else {
        desk.notice = () => t('list.notDone');
      }
    } else {
      await desk.stop(answer, {});
    }
    if (!desk.closed()) {
      await onback();
    }
  }
</script>

<Step {desk} title={t('admin.limits.of', { login })}>
  <p id="{uid}-now">
    {t('admin.limits.now', { used: limits.used, count: limits.most })}
  </p>
  <AccountForm
    labelledby="{uid}-now"
    submit={t('admin.limits.save')}
    working={t('factor.working')}
    check={() => {
      wrong = mode === 'own' && sitesTyped(typed) === undefined;
      return wrong ? 'sites' : undefined;
    }}
    send={save}
  >
    <RadioGroup
      label={t('admin.quotas.sites')}
      name="mode"
      options={[
        {
          value: 'instance',
          label: t('admin.limits.instance'),
          hint: t('admin.limits.instanceHint'),
        },
        { value: 'own', label: t('admin.limits.own') },
      ]}
      bind:value={mode}
    />
    {#if mode === 'own'}
      <Input
        keepHint
        label={t('admin.limits.sites')}
        hint={t('admin.limits.hint', { max: MAX_SITES })}
        name="sites"
        inputmode="numeric"
        autocomplete="off"
        error={wrong ? t('admin.limits.invalid', { max: MAX_SITES }) : ''}
        oninput={() => {
          wrong = false;
        }}
        bind:value={typed}
      />
    {/if}
  </AccountForm>
  <div>
    <Button
      variant="secondary"
      disabled={desk.working}
      onclick={() => {
        desk.clear();
        void onback();
      }}
    >
      {t('factor.cancel')}
    </Button>
  </div>
</Step>
