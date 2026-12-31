import type { Request } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';
import { problem, type Answer } from './account-api.ts';

// The reports about sites of the mocked API, and the sites that a moderator took down (#55, ADR 0082 and 0084), with the blocklist.

type Schemas = components['schemas'];
export type MockCase = Omit<Schemas['ReportCaseDocument'], 'etag'>;

const NOW = '2026-12-26T10:00:00Z';
const ONE = /^(GET|POST) \/admin\/reports\/(\d+)(\/handle)?$/;
const BLOCK = /^(GET|PUT|DELETE) \/admin\/site-blocks\/([a-z0-9.-]+)$/;
const BAN = /^POST \/admin\/reports\/(\d+)\/ban-owner$/;
const ENTRY = /^(PUT|DELETE) \/admin\/blocklist\/(.+)$/;

export class MockReports {
  intake: Schemas['Intake'] = 'on';
  cases: MockCase[] = [];
  /** Sites that were taken down before. */
  blocked: Schemas['ReportedSite'][] = [];

  /** What moderators say about the blocks, by the id of the site. */
  readonly blocks = new Map<number, Omit<Schemas['SiteBlockDocument'], 'meta'>>();
  /** What owners say against them. */
  readonly appeals = new Map<number, Schemas['AppealDocument']>();
  /** Sites that nobody has reported, which can be blocked by hand. */
  sites: Schemas['ReportedSite'][] = [];
  /** The blocklist: the reason of each entry. */
  readonly entries = new Map<string, string>();
  /** Whether the session has proved lately who it is. */
  fresh = false;

  /** Somebody sends one more report about the site of the first case. */
  arrive(report: Schemas['ReportDocument']): void {
    this.cases = this.cases.map((one, index) =>
      index === 0 ? { ...one, count: one.count + 1, reports: [...one.reports, report] } : one,
    );
  }

  /** The answer to what is about reports and blocks; `undefined`: it is about something else. */
  answer(operation: string, request: Request, allowed: boolean): Answer | undefined {
    const ban = BAN.exec(operation);
    const entry = ENTRY.exec(operation);
    const isBlocklist = operation === 'GET /admin/blocklist';
    const one = ONE.exec(operation);
    const block = BLOCK.exec(operation);
    const isList = operation === 'GET /admin/reports';
    const isBlocks = operation === 'GET /admin/site-blocks';
    if (![one, block, ban, entry].some(Boolean) && !isList && !isBlocks && !isBlocklist) {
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
      const appealed = new URL(request.url()).searchParams.get('appealed') === 'true';
      const sites = this.blocked.filter(({ id }) => !appealed || this.appeals.has(id));
      return {
        status: 200,
        body: { sites } satisfies Schemas['SiteBlockList'],
      };
    }
    if (isBlocklist) {
      return this.#blocklist(new URL(request.url()).searchParams.get('kind'));
    }
    if (entry !== null) {
      return this.#entry(String(entry[1]), decodeURIComponent(String(entry[2])), request);
    }
    if (block !== null) {
      const [, method, where] = block;
      return method === 'DELETE'
        ? this.#release(Number(where), request)
        : this.#block(String(method), String(where), request);
    }
    if (ban !== null) {
      return this.#ban(Number(ban[1]), request);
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
    const {
      take_down: takenDown,
      delete_site: deleted,
      note = '',
      owner_message: message = '',
      block_content: blockContent = true,
    } = request.postDataJSON() as Schemas['HandleReportRequest'];
    const { site } = found;
    if (takenDown && !site) {
      return problem(409, 'conflict');
    }
    const next: MockCase = {
      ...found,
      handling: { handled_at: NOW, taken_down: takenDown, note },
      ...(takenDown && site
        ? { site: deleted === true ? null : { ...site, blocked_since: NOW, block_etag: '"b1"' } }
        : {}),
    };
    this.cases = this.cases.map((one) => (one === found ? next : one));
    if (takenDown && next.site) {
      this.blocked = [...this.blocked, next.site];
      this.blocks.set(next.site.id, {
        note,
        message,
        appeal_note: '',
        block_content: blockContent,
      });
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
    if (request.headers()['if-match'] !== site.block_etag) {
      return problem(412, 'precondition-failed');
    }
    this.blocked = this.blocked.filter((one) => one !== site);
    return {
      status: 200,
      body: {
        dry_run: false,
        site: { ...site, blocked_since: null, block_etag: null },
      } satisfies Schemas['SiteBlockEnded'],
    };
  }

  /** Reads what is said about a block, or writes it: also for a site that is not blocked yet, by its address. */
  #block(method: string, where: string, request: Request): Answer {
    const known = [...this.blocked, ...this.sites];
    const site = known.find(({ id, address }) => String(id) === where || address === where);
    if (site === undefined || (method === 'GET' && !this.blocked.includes(site))) {
      return problem(404, 'not-found');
    }
    const document = (of: Schemas['ReportedSite']): Schemas['SiteBlockDocument'] => ({
      ...(this.blocks.get(site.id) ?? {
        note: '',
        message: '',
        appeal_note: '',
        block_content: true,
      }),
      meta: {
        etag: String(of.block_etag),
        blocked_since: NOW,
        appeal: this.appeals.get(site.id) ?? null,
        site: of,
      },
    });
    if (method === 'GET') {
      return { status: 200, body: document(site) };
    }
    const isNew = !this.blocked.includes(site);
    if (isNew !== (request.headers()['if-none-match'] === '*')) {
      return problem(412, 'precondition-failed');
    }
    const next = { ...site, blocked_since: NOW, block_etag: '"b2"' };
    this.blocks.set(site.id, request.postDataJSON() as Omit<Schemas['SiteBlockDocument'], 'meta'>);
    this.blocked = [...this.blocked.filter((one) => one !== site), next];
    return {
      status: isNew ? 201 : 200,
      body: {
        result: isNew ? 'created' : 'updated',
        dry_run: false,
        diff: [],
        resource: document(next),
      } satisfies Schemas['SiteBlockWritten'],
    };
  }

  #ban(id: number, request: Request): Answer {
    const found = this.cases.find((one) => one.id === id);
    if (found === undefined) {
      return problem(404, 'not-found');
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    const { reason } = request.postDataJSON() as Schemas['BanOwnerRequest'];
    const next: MockCase = { ...found, ban: { banned_at: NOW, reason } };
    this.cases = this.cases.map((one) => (one === found ? next : one));
    return { status: 200, body: { dry_run: false, case: this.#document(next) } };
  }

  #blocklist(kind: string | null): Answer {
    const all = [...this.entries].map(([entry, reason]) => ({
      entry,
      reason,
      site: null,
      meta: { etag: '"e1"' },
    }));
    const of = (one: string): number =>
      all.filter(({ entry }) => entry.startsWith(`${one}:`)).length;
    return {
      status: 200,
      body: {
        entries: all.filter(({ entry }) => kind === null || entry.startsWith(`${kind}:`)),
        counts: [
          { kind: 'sha256', count: of('sha256'), most: 10_000 },
          { kind: 'path', count: of('path'), most: 100 },
          { kind: 'text', count: of('text'), most: 50 },
        ],
      },
    };
  }

  #entry(method: string, entry: string, request: Request): Answer {
    if (method === 'DELETE') {
      return this.entries.delete(entry)
        ? { status: 200, body: { result: 'deleted', dry_run: false, diff: [] } }
        : problem(404, 'not-found');
    }
    if (entry !== entry.toLowerCase()) {
      return problem(400, 'bad-request');
    }
    if (this.entries.has(entry)) {
      return problem(412, 'precondition-failed');
    }
    this.entries.set(entry, (request.postDataJSON() as Schemas['BlocklistEntry']).reason);
    return { status: 201, body: { result: 'created', dry_run: false, diff: [] } };
  }
}
