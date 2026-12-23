import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

// The settings group `tools` (A-09, ADR 0038) takes the ids of the tools. The server keeps them as a
// list (`stuffcloud_core::tool_switches::TOOL_IDS`); the `openapi` job keeps `docs/api/openapi.json`
// equal to it, and this test keeps that document equal to the directories in `src/tools`, so a new
// or renamed tool that an admin could not switch off fails CI.
const OPENAPI = resolve(import.meta.dirname, '../../../../docs/api/openapi.json');
const TOOLS = resolve(import.meta.dirname, '../src/tools');

function documentedIds(): readonly string[] {
  const document = JSON.parse(readFileSync(OPENAPI, 'utf8')) as {
    components: { schemas: Record<string, { readonly enum: readonly string[] } | undefined> };
  };
  const schema = document.components.schemas['ToolId'];
  if (schema === undefined) {
    throw new Error('the OpenAPI document has no ToolId schema');
  }
  return schema.enum;
}

describe('ids of the tools settings group', () => {
  it('are exactly the tools of the web app (else change TOOL_IDS in crates/core/src/tool_switches.rs)', () => {
    const tools = readdirSync(TOOLS, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => entry.name)
      .sort();
    expect(tools.length).toBeGreaterThan(0);
    expect(documentedIds()).toEqual(tools);
  });
});
