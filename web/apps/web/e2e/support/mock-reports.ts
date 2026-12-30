import type { Request } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';
import { problem, type Answer } from './account-api.ts';

// The reports about sites of the mocked API, and the sites that a moderator took down (#55, ADR 0082).

type Schemas = components['schemas'];
export type MockCase = Omit<Schemas['ReportCaseDocument'], 'etag'>;

const NOW = '2026-12-26T10:00:00Z';
const ONE = /^(GET|POST) \/admin\/reports\/(\d+)(\/handle)?$/;
const BLOCK = /^DELETE \/admin\/site-blocks\/(\d+)$/;

export class MockReports {
  intake: Schemas['Intake'] = 'on';
  cases: MockCase[] = [];
  /** Sites that were taken down before. */
  blocked: Schemas['ReportedSite'][] = [];

  /** Somebody sends one more report about the site of the first case. */
  arrive(report: Schemas['ReportDocument']): void {
    this.cases = this.cases.map((one, index) =>
      index === 0 ? { ...one, count: one.count + 1, reports: [...one.reports, report] } : one,
    );
  }

  /** The answer to what is about reports and blocks; `undefined`: it is about something else. */
  answer(operation: string, request: Request, allowed: boolean): Answer | undefined {
    const one = ONE.exec(operation);
    const block = BLOCK.exec(operation);
    const isList = operation === 'GET /admin/reports';
    const isBlocks = operation === 'GET /admin/site-blocks';
    if (one === null && block === null && !isList && !isBlocks) {
      return undefined;
    }
    if (!allowed) {
      return problem(403, 'forbidden');
    }
    if (isList) {
      const handled = new URL(request.url()).searchParams.get('state') === 'handled';
      return {
        status: 200,
        body: {
          intake: this.intake,
          cases: this.cases
            .filter(({ handling }) => (handling !== undefined) === handled)
            .map((found) => this.#document(found)),
        } satisfies Schemas['ReportList'],
      };
    }
    if (isBlocks) {
      return {
        status: 200,
        body: { sites: this.blocked } satisfies Schemas['SiteBlockList'],
      };
    }
    if (block !== null) {
      return this.#release(Number(block[1]), request);
    }
    const found = this.cases.find(({ id }) => id === Number(one?.[2]));
    if (found === undefined) {
      return problem(404, 'not-found');
    }
    return one?.[1] === 'GET'
      ? { status: 200, body: this.#document(found) }
      : this.#handle(found, request);
  }

  #document(found: MockCase): Schemas['ReportCaseDocument'] {
    return { ...found, etag: `"case-${String(found.id)}-${String(found.count)}"` };
  }

  #handle(found: MockCase, request: Request): Answer {
    const based = request.headers()['if-match'];
    if (found.handling !== undefined) {
      return problem(409, 'conflict');
    }
    if (based !== undefined && based !== this.#document(found).etag) {
      return problem(412, 'precondition-failed');
    }
    const { take_down: takenDown, note = '' } =
      request.postDataJSON() as Schemas['HandleReportRequest'];
    const { site } = found;
    if (takenDown && !site) {
      return problem(409, 'conflict');
    }
    const next: MockCase = {
      ...found,
      handling: { handled_at: NOW, taken_down: takenDown, note },
      ...(takenDown && site ? { site: { ...site, blocked_since: NOW } } : {}),
    };
    this.cases = this.cases.map((one) => (one === found ? next : one));
    if (takenDown && next.site) {
      this.blocked = [...this.blocked, next.site];
    }
    return {
      status: 200,
      body: { dry_run: false, case: this.#document(next) } satisfies Schemas['ReportHandled'],
    };
  }

  #release(id: number, request: Request): Answer {
    const site = this.blocked.find((one) => one.id === id);
    if (site === undefined) {
      return problem(404, 'not-found');
    }
    if (request.headers()['if-match'] !== site.etag) {
      return problem(412, 'precondition-failed');
    }
    this.blocked = this.blocked.filter((one) => one !== site);
    return {
      status: 200,
      body: {
        dry_run: false,
        site: { ...site, blocked_since: null },
      } satisfies Schemas['SiteBlockEnded'],
    };
  }
}
