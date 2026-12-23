<script lang="ts">
  import { Button, Input } from '@mozra-the-great/kern';
  import { tick } from 'svelte';
  import { t } from '../../i18n/pages/account.ts';
  import { keepingFocus } from '../focus.ts';

  interface Props {
    /** Name of the form: the id of the page heading. */
    labelledby: string;
    /** Resolves to `true` when the credentials were wrong. */
    onsubmit: (login: string, password: string) => Promise<boolean>;
  }

  let { labelledby, onsubmit }: Props = $props();

  let form: HTMLFormElement | undefined = $state();
  let login = $state('');
  let password = $state('');
  let checked = $state(false);
  let busy = $state(false);

  const loginError = $derived(checked && login.trim() === '' ? t('login.nameMissing') : '');
  const passwordError = $derived(checked && password === '' ? t('login.passwordMissing') : '');

  function focusField(name: 'username' | 'password'): void {
    form?.querySelector<HTMLInputElement>(`input[name="${name}"]`)?.focus();
  }

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (busy) {
      return;
    }
    checked = true;
    if (login.trim() === '' || password === '') {
      focusField(login.trim() === '' ? 'username' : 'password');
      return;
    }
    checked = false;
    busy = true;
    const wrong = await keepingFocus(async () => {
      const refused = await onsubmit(login.trim(), password);
      busy = false;
      await tick();
      return refused;
    });
    if (wrong) {
      password = '';
      focusField('password');
    }
  }
</script>

<!--
  `method="post"`: should the handler ever be missing, the browser must not put the password in the address.
  `username` and `current-password` are the names password managers look for.
-->
<form
  method="post"
  novalidate
  aria-labelledby={labelledby}
  bind:this={form}
  onsubmit={(event) => void submit(event)}
>
  <Input
    label={t('login.name')}
    name="username"
    autocomplete="username"
    autocapitalize="none"
    spellcheck={false}
    error={loginError}
    bind:value={login}
  />
  <Input
    label={t('login.password')}
    type="password"
    name="password"
    autocomplete="current-password"
    error={passwordError}
    bind:value={password}
  />
  <div>
    <Button type="submit" loading={busy} loadingLabel={t('login.working')}>
      {t('login.submit')}
    </Button>
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
  }
</style>
