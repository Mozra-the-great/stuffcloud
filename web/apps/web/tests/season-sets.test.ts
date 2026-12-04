import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { SEASON_SETS, isSeasonChoice } from '@mozra-the-great/kern';
import { describe, expect, it } from 'vitest';

// The settings group `appearance` (SPEC 12, #199) accepts `auto`, `off` and kern's set ids. The
// server keeps the ids as a Rust enum (`stuffcloud_core::settings::SeasonChoice`); the `openapi`
// job keeps `docs/api/openapi.json` equal to it, and this test keeps that document equal to the
// installed kern package, so a set kern adds, drops or renames fails CI until the enum follows.
const OPENAPI = resolve(import.meta.dirname, '../../../../docs/api/openapi.json');

interface EnumSchema {
  readonly enum: readonly string[];
}

function seasonChoiceEnum(): readonly string[] {
  const document = JSON.parse(readFileSync(OPENAPI, 'utf8')) as {
    components: { schemas: Record<string, EnumSchema | undefined> };
  };
  const schema = document.components.schemas['SeasonChoice'];
  if (schema === undefined) {
    throw new Error('the OpenAPI document has no SeasonChoice schema');
  }
  return schema.enum;
}

describe('season choices of the appearance settings group', () => {
  it('are auto, off and exactly kern’s sets in kern’s order', () => {
    expect(seasonChoiceEnum()).toEqual(['auto', 'off', ...SEASON_SETS]);
  });

  it('are each a choice kern’s setSeason takes', () => {
    for (const choice of seasonChoiceEnum()) {
      expect(isSeasonChoice(choice), choice).toBe(true);
    }
    expect(isSeasonChoice('spring')).toBe(false);
  });
});
