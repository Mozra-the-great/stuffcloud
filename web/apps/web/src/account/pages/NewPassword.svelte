<script lang="ts">
  import { Input } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/account.ts';
  import type { FieldErrors } from '../new-password.ts';

  /** The two fields of a new password; `new-password` makes a password manager offer one. */
  interface Props {
    password: string;
    repeated: string;
    errors: FieldErrors;
    /** The field was edited: its error is out of date. */
    onedit: (name: string) => void;
  }

  let { password = $bindable(), repeated = $bindable(), errors, onedit }: Props = $props();

  const passwordError = $derived(errors['new-password']);
  const repeatError = $derived(errors['repeat-password']);
</script>

<Input
  label={t('password.new')}
  hint={t('password.newHint')}
  keepHint
  type="password"
  name="new-password"
  autocomplete="new-password"
  error={passwordError === undefined ? '' : t(passwordError)}
  oninput={() => {
    onedit('new-password');
  }}
  bind:value={password}
/>
<Input
  label={t('password.repeat')}
  type="password"
  name="repeat-password"
  autocomplete="new-password"
  error={repeatError === undefined ? '' : t(repeatError)}
  oninput={() => {
    onedit('repeat-password');
  }}
  bind:value={repeated}
/>
