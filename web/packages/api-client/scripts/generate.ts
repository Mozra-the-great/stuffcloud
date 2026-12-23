/**
 * Generates `src/generated/schema.d.ts` from an OpenAPI document.
 *
 *   pnpm --filter @stuffcloud/api-client generate -- --input <openapi.json> [--check]
 *
 * With `--check` nothing is written; the script fails when the committed file differs from
 * what would be generated. CI uses this to reject a stale client once `app` exists (A-01).
 */
import { run } from './generate-lib.ts';

const { status, stderr } = await run(process.argv.slice(2));
process.stderr.write(stderr);
process.exitCode = status;
