import type { TokenApi } from '../account/tokens/tokens.ts';

/** The API tokens of all accounts, or of the account `of` (#39). */
export function accountTokens(of?: string): TokenApi {
  return {
    list: (client) =>
      of === undefined
        ? client.GET('/api/v1/admin/tokens')
        : client.GET('/api/v1/admin/users/{login}/tokens', { params: { path: { login: of } } }),
    put: (client, { owner, name }, body, params) =>
      client.PUT('/api/v1/admin/users/{login}/tokens/{name}', {
        params: { path: { login: owner, name }, ...params },
        body,
      }),
    revoke: (client, { owner, name }, params) =>
      client.DELETE('/api/v1/admin/users/{login}/tokens/{name}', {
        params: { path: { login: owner, name }, ...params },
      }),
    rotate: (client, { owner, name }, params) =>
      client.POST('/api/v1/admin/users/{login}/tokens/{name}/rotate', {
        params: { path: { login: owner, name }, ...params },
      }),
    revokeAll: (client, owner, params) =>
      client.DELETE('/api/v1/admin/users/{login}/tokens', {
        params: { path: { login: owner }, ...params },
      }),
  };
}
