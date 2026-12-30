<script lang="ts">
  import { Button, Mascot, StatusMessage } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type LegalKey } from '../../i18n/pages/legal.ts';
  import facts from '../../legal/facts.json';
  import {
    additionsOf,
    DEFAULT_RETENTION,
    readLegal,
    readRetention,
    type Legal,
    type Retention,
  } from '../../legal/legal.ts';
  import { DATA_PATH } from '../../account/paths.ts';
  import { IMPRINT_PATH } from '../../legal/paths.ts';
  import { days, hours, periodOf, type Period } from '../../legal/period.ts';
  import { MASCOT_URLS } from '../mascots.ts';
  import './page.css';
  import './legal.css';

  /**
   * What the software stores (A-12, ADR 0044). The text is part of the app, so it is there without an account
   * and without the server; only the periods and what the operator adds are asked for.
   */
  let legal = $state.raw<Legal | undefined>();
  let retention = $state.raw<Retention | undefined>();
  let asked = $state(false);
  let asking = $state(false);
  let heading: HTMLElement | undefined = $state();

  const periods = $derived(retention ?? DEFAULT_RETENTION);
  const additions = $derived(additionsOf(legal, i18n.locale));
  const complete = $derived(legal !== undefined && retention !== undefined);

  async function ask(): Promise<void> {
    asking = true;
    [legal, retention] = await Promise.all([
      readLegal(window.location.origin),
      readRetention(window.location.origin),
    ]);
    asking = false;
    asked = true;
  }

  async function askAgain(): Promise<void> {
    await ask();
    if (complete) {
      // The button is gone: go on at the top, where the text has changed.
      heading?.focus();
    }
  }

  onMount(() => {
    void ask();
  });

  function text({ value, unit }: Period): string {
    return i18n.number(value, { style: 'unit', unit, unitDisplay: 'long' });
  }

  type Line = LegalKey | readonly [LegalKey, Readonly<Record<string, string>>];

  function say(line: Line): string {
    return typeof line === 'string' ? t(line) : t(line[0], line[1]);
  }

  const cleanUp = $derived(text(periodOf(facts.cleanUpMinutes)));
  const providerTime = $derived(text(periodOf(facts.providerLoginMinutes)));
  const held = $derived({
    time: text(days(facts.nameHoldDays)),
    after: text(hours(facts.nameHoldAfterHours)),
  });

  const sections = $derived<readonly (readonly [LegalKey, readonly Line[]])[]>([
    ['privacy.tools.title', ['privacy.tools.text']],
    [
      'privacy.visit.title',
      [
        'privacy.visit.log',
        [
          'privacy.visit.throttle',
          { address: text(hours(facts.addressHours)), name: text(hours(facts.nameHours)) },
        ],
        [
          'privacy.visit.known',
          { time: text(days(facts.knownAddressDays)), count: i18n.number(facts.knownAddresses) },
        ],
        ['privacy.visit.memory', { time: cleanUp }],
        'privacy.visit.others',
      ],
    ],
    ['privacy.account.title', ['privacy.account.data', 'privacy.account.why']],
    [
      'privacy.signIn.title',
      [
        [
          'privacy.signIn.session',
          {
            max: text(periodOf(periods.session_max_minutes)),
            idle: text(periodOf(periods.session_idle_minutes)),
          },
        ],
        'privacy.signIn.passkey',
        ['privacy.signIn.app', { time: text(hours(facts.wrongCodeHours)) }],
        'privacy.signIn.codes',
        'privacy.signIn.deadline',
        [
          'privacy.signIn.links',
          {
            reset: text(periodOf(facts.resetLinkMinutes)),
            invitation: text(days(facts.invitationDays)),
            step: text(periodOf(facts.loginStepMinutes)),
          },
        ],
        ['privacy.signIn.tokens', { count: i18n.number(facts.tokenPrefix) }],
        ['privacy.signIn.changes', { count: i18n.number(facts.changesKept) }],
        ['privacy.signIn.cleanUp', { time: cleanUp }],
        ['privacy.signIn.counts', { time: text(hours(facts.nameHours)) }],
      ],
    ],
    [
      'privacy.provider.title',
      [
        'privacy.provider.text',
        'privacy.provider.received',
        ['privacy.provider.stored', { time: providerTime }],
        'privacy.provider.learns',
      ],
    ],
    [
      'privacy.sites.title',
      [
        'privacy.sites.text',
        ['privacy.sites.held', held],
        'privacy.sites.limit',
        ['privacy.sites.reports', { time: text(days(facts.reportDays)) }],
        ['privacy.sites.blocked', { hold: held.time }],
        'privacy.sites.nobody',
      ],
    ],
    ['privacy.audit.title', [['privacy.audit.text', { time: text(days(periods.audit_log_days)) }]]],
    [
      'privacy.deletion.title',
      [
        [
          'privacy.deletion.text',
          {
            time: cleanUp,
            longest: text(periodOf(facts.cleanUpMinutes + facts.rebuildPauseMinutes)),
          },
        ],
        'privacy.deletion.audit',
        ['privacy.deletion.names', held],
        [
          'privacy.deletion.memory',
          {
            mail: text(periodOf(facts.lastMailMinutes)),
            hash: text(hours(facts.deletedAddressHours)),
            copy: text(hours(facts.copyRequestHours)),
          },
        ],
        'privacy.deletion.backups',
      ],
    ],
    ['privacy.mail.title', ['privacy.mail.text']],
    ['privacy.others.title', ['privacy.others.text']],
  ]);

  const cookies = $derived<readonly (readonly [string, Line])[]>([
    [
      facts.cookies.session,
      ['privacy.cookies.session', { time: text(periodOf(periods.session_max_minutes)) }],
    ],
    [facts.cookies.csrf, 'privacy.cookies.csrf'],
    [facts.cookies.provider, ['privacy.cookies.provider', { time: providerTime }]],
  ]);

  const stored: readonly (readonly [string, Line])[] = [
    [facts.storage.locale, 'privacy.storage.locale'],
    [facts.storage.season, 'privacy.storage.season'],
    [facts.storage.tools, 'privacy.storage.tools'],
    [facts.storage.provider, 'privacy.storage.provider'],
    [`${facts.cachePrefix}…`, 'privacy.storage.cache'],
  ];
</script>

{#snippet names(entries: readonly (readonly [string, Line])[])}
  <dl>
    {#each entries as [name, line] (name)}
      <dt><code>{name}</code></dt>
      <dd>{say(line)}</dd>
    {/each}
  </dl>
{/snippet}

<section class="page legal">
  <Mascot name="stuffy" src={MASCOT_URLS.stuffy} scale={8} compactScale={6} />
  <h1 class="page-title" tabindex="-1" bind:this={heading}>{t('privacy.title')}</h1>
  <p class="note">{t('privacy.template')}</p>
  <StatusMessage kind="alert" message={asked && !complete ? t('legal.unanswered') : ''} />
  {#if asked && !complete}
    <div>
      <Button
        variant="secondary"
        loading={asking}
        loadingLabel={t('legal.loading')}
        onclick={() => void askAgain()}
      >
        {t('legal.retry')}
      </Button>
    </div>
  {/if}

  <h2>{t('privacy.short.title')}</h2>
  <ul>
    <li>{t('privacy.short.tools')}</li>
    <li>{t('privacy.short.tracking')}</li>
    <li>{t('privacy.short.cookies')}</li>
  </ul>

  <h2>{t('privacy.who.title')}</h2>
  <p>{t('privacy.who.text')}</p>
  <p><a href={IMPRINT_PATH}>{t('imprint.title')}</a></p>

  {#if additions !== undefined}
    <h2>{t('privacy.operator.title')}</h2>
    <p class="own" lang={additions.lang}>{additions.text}</p>
  {/if}

  {#each sections as [title, lines] (title)}
    <h2>{t(title)}</h2>
    {#each lines as line, n (n)}
      <p>{say(line)}</p>
    {/each}
  {/each}

  <h2>{t('privacy.cookies.title')}</h2>
  <p>{t('privacy.cookies.text')}</p>
  {@render names(cookies)}
  <p>{t('privacy.cookies.site')}</p>
  {@render names([
    [facts.siteCookie, ['privacy.cookies.siteText', { time: text(hours(facts.siteCookieHours)) }]],
  ])}

  <h2>{t('privacy.storage.title')}</h2>
  <p>{t('privacy.storage.text')}</p>
  {@render names(stored)}

  <h2>{t('privacy.banner.title')}</h2>
  <p>{t('privacy.banner.text')}</p>

  <h2>{t('privacy.rights.title')}</h2>
  <p>{t('privacy.rights.text')}</p>
  <p><a href={DATA_PATH}>{t('privacy.rights.link')}</a></p>
</section>
