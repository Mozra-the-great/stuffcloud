<script lang="ts" generics="Item">
  import { Button } from '@mozra-the-great/kern';
  import type { Desk } from '../../account/desk/desk.svelte.ts';
  import Step from '../../account/desk/Step.svelte';
  import { t } from '../../i18n/pages/zones.ts';
  import type { Stranded } from '../zones.ts';
  import SitesInTheWay from './SitesInTheWay.svelte';

  /** A service account that was not deleted, because it has sites (SF50). */
  interface Props {
    desk: Desk<Item>;
    login: string;
    stranded: Stranded;
    onback: () => void;
  }

  let { desk, login, stranded, onback }: Props = $props();
</script>

<Step {desk} title={t('zones.blocked')}>
  <SitesInTheWay what={t('zones.accountBlocked', { login, count: stranded.total })} {stranded} />
  <div>
    <Button onclick={onback}>{t('zones.backToList')}</Button>
  </div>
</Step>
