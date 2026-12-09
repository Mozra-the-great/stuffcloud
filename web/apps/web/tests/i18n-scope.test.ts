import { render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '../src/i18n/index.ts';
import { defineMessages } from '../src/i18n/scope.ts';
import type { Message } from '../src/i18n/types.ts';
import { baseScope, probeScope } from './fixtures/scope-messages.ts';
import ScopeProbe from './ScopeProbe.svelte';

afterEach(() => {
  i18n.setLocale('en');
});

describe('defineMessages', () => {
  it('translates its own texts, interpolates and pluralises in the current language', () => {
    i18n.setLocale('en');
    expect(probeScope.t('probe.greeting', { name: 'Ada' })).toBe('Hello Ada');
    expect(baseScope.t('probe.base.count', { count: 1 })).toBe('1 item');
    expect(baseScope.t('probe.base.count', { count: 2000 })).toBe('2,000 items');
    i18n.setLocale('de');
    expect(probeScope.t('probe.greeting', { name: 'Ada' })).toBe('Hallo Ada');
    expect(baseScope.t('probe.base.count', { count: 1 })).toBe('1 Eintrag');
    expect(baseScope.t('probe.base.count', { count: 2000 })).toBe('2.000 Einträge');
  });

  it('reads the texts of its bases, then the shell catalogue', () => {
    i18n.setLocale('de');
    expect(probeScope.t('probe.base.hello')).toBe('Hallo aus der Basis');
    expect(probeScope.t('nav.menu')).toBe('Menü');
    i18n.setLocale('en');
    expect(probeScope.t('probe.base.hello')).toBe('Hello from the base');
    expect(probeScope.t('nav.menu')).toBe('Menu');
  });

  it('does not know the texts of a scope it does not name as a base', () => {
    // The base does not see its dependents either: the typed key stops a tool from using the texts
    // of another tool, and at run time the key itself shows, never someone else's text.
    expect(baseScope.lookup('en', 'probe.greeting')).toBeUndefined();
    expect(probeScope.lookup('en', 'probe.greeting')).toBe('Hello {name}');
    expect(probeScope.lookup('de', 'probe.base.hello')).toBe('Hallo aus der Basis');
    expect(probeScope.lookup('en', 'nav.menu')).toBeUndefined();
  });

  it('keeps the scope, its bases and its catalogues inspectable for the catalogue checks', () => {
    expect(probeScope.bases).toEqual([baseScope]);
    expect(baseScope.bases).toEqual([]);
    expect(Object.keys(probeScope.catalogs.en)).toEqual(['probe.greeting', 'probe.only.en']);
    expect(Object.keys(probeScope.catalogs.de)).toEqual(Object.keys(probeScope.catalogs.en));
  });

  it('shows an unknown key as the key itself, never a text of the object prototype', () => {
    expect(probeScope.t('nav.menu')).toBe('Menu');
    const loose = probeScope.t as (key: string) => string;
    expect(loose('constructor')).toBe('constructor');
    expect(loose('toString')).toBe('toString');
    expect(loose('probe.missing')).toBe('probe.missing');
    expect(probeScope.lookup('en', '__proto__')).toBeUndefined();
  });

  it('falls back to English when a German text is missing at run time', () => {
    // The compiler and the catalogue check stop an incomplete catalogue; a page still must not break.
    const incomplete = { 'probe.a': 'Ein' } as Readonly<Record<'probe.a' | 'probe.b', Message>>;
    const scope = defineMessages({ 'probe.a': 'A', 'probe.b': 'B' }, incomplete);
    i18n.setLocale('de');
    expect(scope.t('probe.a')).toBe('Ein');
    expect(scope.t('probe.b')).toBe('B');
  });
});

describe('a scope in a rendered page', () => {
  it('switches language in place: no reload, no flash of keys', async () => {
    i18n.setLocale('en');
    render(ScopeProbe);
    expect(screen.getByTestId('own').textContent).toBe('Hello Ada');
    expect(screen.getByTestId('base').textContent).toBe('Hello from the base');
    expect(screen.getByTestId('shell').textContent).toBe('Menu');

    const seen: string[] = [];
    const watch = new MutationObserver(() => {
      seen.push(...['own', 'base', 'shell'].map((id) => screen.getByTestId(id).textContent));
    });
    watch.observe(document.body, { subtree: true, childList: true, characterData: true });
    i18n.setLocale('de');
    await tick();
    watch.disconnect();

    expect(screen.getByTestId('own').textContent).toBe('Hallo Ada');
    expect(screen.getByTestId('base').textContent).toBe('Hallo aus der Basis');
    expect(screen.getByTestId('shell').textContent).toBe('Menü');
    expect(seen.filter((text) => /^(probe|nav)\./.test(text))).toEqual([]);
  });
});

describe('type safety of a scope', () => {
  it('does not compile with a missing, an extra or an unknown key', () => {
    // Each directive below fails the typecheck (`pnpm typecheck`, part of CI) when the line under it compiles.
    // @ts-expect-error the German texts lack 'probe.b'
    defineMessages({ 'probe.a': 'A', 'probe.b': 'B' }, { 'probe.a': 'A' });
    // @ts-expect-error the German texts have a key the English ones lack
    defineMessages({ 'probe.a': 'A' }, { 'probe.a': 'A', 'probe.x': 'X' });
    // @ts-expect-error a key of no catalogue
    expect(probeScope.t('probe.nope')).toBe('probe.nope');
    // @ts-expect-error the text of another tool is not offered, though the key exists
    expect(probeScope.t('base64.error.empty')).toBe('base64.error.empty');
  });
});
