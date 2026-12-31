# `crates/core`

Domain types and validation, API building blocks. No I/O.

## Hosting (`src/`)

- `anonymous_sites.rs`: what sites without an account may have and how long they last, the settings group `anonymous-sites`; ADR 0083
- `archive_settings.rs`: what archives that become sites may take of the server, the settings group `archives`; ADR 0065
- `blocklist.rs`: the entries of the blocklist and how paths and texts are compared, in time that is linear; ADR 0084
- `blocklist_limits.rs`: how many entries the blocklist can have, the settings group `blocklist`; ADR 0084
- `caddy.rs`: the text of `docker/caddy/serving.caddy`; ADR 0049
- `content_type.rs`: which files a site may hold and as what they are served, a table of `docs/security/hosting.md`
- `headers.rs`: the response headers of the app and of sites, a table of `docs/security/hosting.md`
- `held_name.rs`: the query of the held names
- `hosting.rs`: zone rules, `may_host`
- `hosting_period.rs`: the seven days a site stays online after its owner lost the right to host it; ADR 0078
- `lifetime.rs`: how long a site may last, the settings group `lifetimes`
- `moderation.rs`: what a moderator sends about reported sites: the queries, the answer to a report, a block, an
  appeal; ADR 0082, ADR 0084
- `password_form.rs`: the form for the password of a site; ADR 0060
- `path.rs`: `SafeRelPath`, the relative path of a file in a site
- `platform_page.rs`: the pages of stuffcloud on a site address, sent by Caddy and `edge`
- `read_once.rs`: the id, the form and the paths of a text that can be read once; ADR 0074
- `site_address.rs`: the host of a site as a request names it, its origin; ADR 0060
- `site_pass.rs`: the cookie of a visitor who gave the password of a site; ADR 0060
- `site_report.rs`: a report about a site: the form, what is left of the note, the file from `edge` to `app`; ADR 0082
- `site_request.rs`: what a client sends about its sites, the rule for the password of one, the queries of a list of
  sites and of files; ADR 0057
- `site_route.rs`: the file that switches a site on, what has to change; ADR 0050
- `site_state.rs`: the life of a site: states, versions, the grace clock; ADR 0056
- `site_text.rs`: what the database keeps of a text besides its raw files; ADR 0067
- `subdomain.rs`: `Subdomain`, the name of a site
- `text_settings.rs`: how large a text can be and whether it can have pictures, the settings group `texts`; ADR 0068
- `unzip.rs`: strict reader of ZIP archives, piece by piece while they arrive; ADR 0065
- `unzip/inflater.rs`: DEFLATE block by block, so that the blocks can be counted; ADR 0065
- `unzip/marks.rs`: no place in an archive where another program would begin to read something else; ADR 0065
- `zip.rs`: writer of ZIP archives that are sent while they are made; ADR 0058
- `zone.rs`: domains, sub-levels, the document of a zone, derived names, the hold of a name; ADR 0047

## API building blocks (`src/`)

- `body.rs`: parsing of the body of a write
- `etag.rs`: entity tags and preconditions
- `field.rs`: field errors
- `hidden_char.rs`: the characters that do not show, from the Unicode data
- `lean.rs`: a document from the bytes of a body, without a tree of all of it; ADR 0067, #532
- `list_query.rs`: what the queries of lists share: strict, percent-decoded
- `query.rs`: the query of a write

## Settings (`src/`)

- `legal.rs`: the settings group `legal`, what the operator says about themselves; ADR 0044
- `provider_only.rs`: accounts that log in through the provider only and for how long after a login there, the settings
  group `provider-only`; ADR 0081
- `required_factor.rs`: whom the instance asks for a second factor and for how long an account may lack it, the settings
  group `second-factor`; ADR 0077, ADR 0080
- `settings.rs`: the shapes of the settings groups
- `tool_switches.rs`: the settings group `tools` + `TOOL_IDS`, one line per tool; ADR 0038

## Requests, sessions and authorisation (`src/`)

- `authorization.rs`: the `Authorization` header (only a well-formed Bearer skips CSRF; EditLink is the edit link of a text, ADR 0069)
- `client_ip.rs`: trusted proxies + X-Forwarded-For + unlisted-proxy detection + who is in the local network
- `cookie.rs`: `__Host-` cookies + `SetCookie` + Cookie lookup
- `csrf.rs`: Origin + CSRF check
- `policy.rs`: the permission matrix + `decide`
- `scope.rs`: permission names + token scopes
- `session.rs`: timeouts, the rule for what begins ahead of the clock, roles
- `throttle.rs`: backoff rule; `throttle::Pace`: a rate with a burst (tokens, files, passwords), which work that has
  begun can overdraw
- `token.rs`: opaque secret tokens (session IDs, CSRF tokens)

## Accounts (`src/`)

- `account.rs`: login names, e-mail addresses, password policy, action bodies
- `account_limits.rs`: what an account may have, over the group `quotas`; ADR 0053, ADR 0061
- `account_usage.rs`: the query of the usage of all accounts; ADR 0062
- `admin_account.rs`: role + state of a person, the query of the list, the rule of the last usable admin; ADR 0033
- `api_token.rs`: API tokens: secret format + visible prefix, token names, expiry timestamps, the `TokenSpec` shape,
  `check_grant`: subset + expiry rules
- `audit.rs`: the query of the audit log, its retention; ADR 0035
- `easy_password.rs`: which passwords are easy to guess: words and rules, bounded in time; ADR 0076
- `factor_deadline.rs`: how much of its time to set up a second factor an account has used up; ADR 0080
- `sign_in_change.rs`: the kinds of changes to the ways to log in and to API tokens; ADR 0040, ADR 0042

## Ways to log in (`src/`)

- `base32.rs`: the text form of TOTP secrets and recovery codes
- `oidc.rs`: the settings group `oidc`, addresses of a provider, roles from groups; ADR 0043
- `oidc_login.rs`: request documents and limits of a login through a provider
- `passkey.rs`: relying party of the app address, passkey ids and names, request documents
- `recovery.rs`: recovery codes
- `second_factor.rs`: login challenge numbers, step-up window, request documents
- `totp.rs`: RFC 6238 codes, drift window, replay rule, otpauth URI

## Mail and secrets (`src/`)

- `keyring.rs`: key file + XChaCha20-Poly1305 with a given nonce
- `mail.rs`: DE/EN mail texts, request document, retry schedule
- `secret.rs`: write-only secrets: `Secret`, the `ref|value|stored` field, binding fields
- `smtp.rs`: the `smtp` settings group + secret references

## Tests (`tests/`)

Property tests (proptest), one file per topic, and the attack corpus:

- `account_limits_properties.rs`
- `account_properties.rs`
- `account_usage_properties.rs`
- `admin_account_properties.rs`
- `api_properties.rs`
- `api_token_properties.rs`
- `anonymous_site_properties.rs`: the ends and limits of sites without an account, who counts as in the local network; ADR 0083
- `audit_properties.rs`
- `auth_properties.rs`
- `blocklist_properties.rs`: the comparison against a slow and obvious one; ADR 0084
- `crafted/`: archives whose records can lie, and a driver of the reader; shared with the tests of `app` and the fuzz
  target
- `easy_password_properties.rs`
- `factor_deadline_properties.rs`: the time an account may lack a second factor, with clocks that are wrong; ADR 0080
- `hidden_char_properties.rs`
- `hosting_period_properties.rs`: the days that a site stays online without the right to host, with clocks that are wrong;
  ADR 0078
- `mail_properties.rs`
- `oidc_properties.rs`
- `passkey_properties.rs`
- `policy_properties.rs`
- `properties.rs`
- `provider_only_properties.rs`: how long a login through the provider lasts, with clocks that are wrong; ADR 0081
- `regression.rs`: attack corpus
- `second_factor_properties.rs`
- `secret_properties.rs`
- `site_password_properties.rs`
- `site_report_properties.rs`
- `site_state_properties.rs`
- `unzip/`: strict reader of what `zip.rs` writes, shared with the tests of `app`
- `zip_properties.rs`
- `zip_reader.rs`: the rules of `unzip.rs`, with a crafted archive for each
- `zip_reader_properties.rs`
- `zone_properties.rs`
