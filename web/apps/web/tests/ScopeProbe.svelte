<script lang="ts">
  import { probeScope } from './fixtures/scope-messages.ts';

  const { t } = probeScope;
</script>

<p data-testid="own">{t('probe.greeting', { name: 'Ada' })}</p>
<p data-testid="base">{t('probe.base.hello')}</p>
<p data-testid="shell">{t('nav.menu')}</p>
