# Single sign-on (OIDC)

People can log in with an account of your own identity provider. [authentik](https://goauthentik.io) is the tested
provider; others work when they meet the [requirements](#what-the-provider-must-do). Why it is built the way it is:
[ADR 0043](adr/0043-oidc-login.md). All names below are examples.

## 1. Set up the provider

| Setting | Value |
|---|---|
| Client type | confidential (with a secret); a public client works too, with PKCE alone |
| Redirect URI | `https://app.example.com/login/oidc`, exactly: your `STUFFCLOUD_APP_URL` and `/login/oidc`, strict matching |
| Grant | authorization code; PKCE with `S256`. authentik has a list of grant types for each provider: "Authorization Code" has to be in it, and a provider made through its API or a blueprint starts with an empty list |
| Signing key | an RSA key of 2048 to 4096 bits (`RS256`) or a P-256 key (`ES256`). Without one authentik signs with the client secret (`HS256`), which is refused |
| Subject (`sub`) | a fixed id that is never given to somebody else, see [below](#which-id-the-provider-sends). In authentik the subject mode "Based on the Hashed User ID" (the default) or "Based on user UUID" |
| Scopes | `openid`, and `profile` and `email` for the login name and the address |

The issuer is what the provider's discovery document says as `issuer`, letter by letter, with or without the slash at
the end. For authentik it is `https://id.example.com/application/o/<slug>/` (issuer mode "each provider has a different
issuer").

### Which id the provider sends

Whoever comes with the `sub` of an account here gets that account. So the provider must send an id that it **never gives to a second
person**, not even after the first one is gone, and that stays when somebody is renamed. OpenID Connect demands this of `sub`, but
providers can be set up otherwise.

- **authentik**: the subject mode of the provider, in its advanced protocol settings. Use "Based on the Hashed User ID" (the default),
  "Based on user ID" or "Based on user UUID". Never use the modes with the username, the email or the UPN: the next person who gets that
  name or address gets the account here as well.
- **Another provider**: look for the setting or the mapping of the claim `sub` (subject, user identifier, name id). It has to be the
  internal number or UUID of the user, not the login name and not the address. To check it, look at the ID token of a test user (many
  providers show one as a preview): `sub` must not be something a person can choose, and must stay the same after you rename the user.

Decide this before the first login. When the `sub` of the people changes later, every link is worth nothing, as with a new issuer.

## 2. Write the settings

In the admin area under "Single sign-on" (`/admin/single-sign-on`), which also shows the redirect URI, or on the host:

```sh
stuffcloud-app settings put oidc < oidc.json
```

```json
{
  "name": "Login of the example",
  "issuer": "https://id.example.com/application/o/stuffcloud/",
  "client_id": "stuffcloud",
  "client_secret": {"ref": "STUFFCLOUD_SECRET_OIDC"},
  "scopes": ["profile", "email"],
  "provisioning": "create",
  "groups_claim": "groups",
  "roles": [{"group": "stuffcloud-admins", "role": "admin"}]
}
```

The same document goes to `PUT /api/v1/settings/oidc` (an admin with a fresh step-up) or into the bootstrap file. Deleting
the group turns single sign-on off.

| Field | Meaning |
|---|---|
| `name` | The text of the button. Everybody can read it |
| `client_secret` | A reference to the variable `STUFFCLOUD_SECRET_...` (or the file `STUFFCLOUD_SECRET_..._FILE`), a value that is stored encrypted (`{"value": "..."}`, needs a [secrets key](../README.md)), or `null` for a public client. Another issuer needs the secret again |
| `scopes` | Asked for besides `openid` |
| `provisioning` | `create`: whoever the provider lets in gets an account at the first login. `linked-only`: only accounts that linked it |
| `groups_claim`, `roles` | Both or neither, see [below](#roles-from-groups) |

With `create` the provider decides who gets an account, whatever the sign-up mode is. In authentik, bind the groups that may to
the application.

## Accounts

- A person is the issuer and the `sub` of the provider, never a name or an address. **If the issuer changes, the links are worth
  nothing**: people log in with their password or passkey and link again. Accounts that came from the provider have neither at first:
  their owners cannot get in, and with `create` the next login through the new provider makes a second, empty account. Give them a
  password with `stuffcloud-app reset-link <login>` first. A dry run says how many accounts it is about, before a new issuer as before
  turning single sign-on off: `lost_logins` in the answer of `settings put oidc --dry-run` and `settings delete oidc --dry-run`, of the
  API with `?dry_run=true`, and in words on the settings page, which asks before it saves another issuer.
- The login name of a new account is `preferred_username`. If it is taken or no login name, the person chooses another.
  Whoever already has an account logs in to it and links the provider (account page, "Manage the sign-in provider"); nothing is linked because names are the same.
- Linking asks for a new login at the provider, also when somebody is logged in there, and says once which account it was: by
  `preferred_username`, or else by the address the provider has checked. When it sends neither, the page says that it does not know.
- Linking and a step-up through the provider need a browser that keeps data for the site in the tab (`sessionStorage`). Without it the page
  says so and does not leave for the provider; the login works, with one click more.
- The address is kept only when the provider says `"email_verified": true` and nobody else has it. authentik says `false`
  by default since 2025.10; a scope mapping of your own changes that, if you do check addresses.
- No second factor is asked for here after a login through the provider: demand it there. That holds for everybody who has a link, also
  when they turn on a second factor here, and the app does not check how the provider let somebody in (`acr`, `amr`).
- The setting that asks for a second factor (`/admin/second-factor`, ADR 0077) does not reach accounts that have no password here: demand the
  factor at the provider for them. An account that has a password as well needs one here, however it logs in. The answer to a
  change of the setting says how many accounts are left to the provider.
- Deleting an account does not lock the person out: with `create`, the next login through the provider makes a new, empty
  account. To keep somebody out, take them out of the application at the provider, or disable the account instead.
- `stuffcloud-app identity list <login>` and `identity unlink <login> <id>` show and remove links. **A new password removes no link**:
  when somebody else had an account in their hands, look at its links too, and remove those the owner does not know. Do that also
  while single sign-on is off: the links stay, and count again as soon as the same issuer is switched on. The owner finds them at
  `/account/provider`, which the account page names below the last changes.

## Roles from groups

With `roles`, every login through the provider sets the role: the highest of the person's groups, `user` without one. The
claim is a list of texts or one text; authentik sends `groups` with the scope `profile`.

- **Take only a claim that people cannot change themselves at the provider.** Whoever can write their own groups, or a profile field
  that the claim is made from, makes themselves an admin here.
- When no entry of `roles` gives `admin`, every admin loses the role at the next login through the provider, except the last one who
  can log in with a password. The settings page says so while you fill it in.
- Whoever leaves a group keeps the role **until the next login through the provider**. To act at once, change the role or
  disable the account here, see [below](#when-somebody-leaves).
- A login that lowers an admin does what a demotion by an admin does: sessions and tokens end. **Service accounts
  stay**: the log has a warning, look at them and their tokens.
- It never takes the last admin who can log in with a password: that login is refused, and the audit log says
  `login.refused_last_admin`.
- Roles changed by hand are overwritten at the next login.

## When somebody leaves

**Removing or locking somebody at the provider does not lock them out here.** The provider tells the app nothing between two logins, so
only the login through the provider ends. All of this goes on, with the role the account had, an admin's too:

| What | How long |
|---|---|
| Sessions that are open | until they time out: 8 hours without use, 7 days at most (the defaults) |
| Passkeys, and the password if there is one | without limit |
| API tokens | until their own end, or without limit |
| Links to another provider login | they count again when that issuer is configured again |

What to do, in this order:

1. **Disable the account here**: in the admin area under the accounts, or on the host with
   `stuffcloud-app user put <login> user disabled`. Nothing of the above works from then on: sessions and
   tokens are gone, passkeys, password and links let nobody in. Open invitations and reset links end too, and its sites go offline.
2. If the person was an admin, look at the **service accounts**: `stuffcloud-app service-account list` and `stuffcloud-app token list`.
   They belong to nobody and stay. Replace every secret that the person may have seen (`token rotate`), and do the same with the
   secrets of the instance, such as the client secret.
3. Read what the account did last: `stuffcloud-app audit list --actor user:<id>`; `user get <login>` shows the id.
4. Delete the account when nobody needs its sites any more. As long as the provider lets the person in, a deleted account comes back as a
   new, empty one; a disabled account stays out.

Whoever only **leaves a group** keeps the role until their next login through the provider. Set the role here to act at once.

## When the provider is down

The login with a password always works, and one admin with a password always remains. Keep that password (and
the second factor) where you find it without the provider. On the host, `stuffcloud-app reset-link <login>` helps too.

## What the provider must do

- Every endpoint (`authorization_endpoint`, `token_endpoint`, `jwks_uri`) is on the origin of the issuer; `https`,
  except on this machine (`localhost`, a name below `.localhost`, a loopback address), and then the name must stand for a loopback
  address: `http` never leaves the machine. No redirects.
- The server reaches the provider itself, within seconds. No proxy is used.
- Its certificate is trusted by the system of the container. For a certificate authority of your own, mount its
  certificate together with the public ones and point `SSL_CERT_FILE` at the file.
- For linking an account and for a step-up it says `auth_time` in the ID token and asks for the password again when the request says `prompt=login` and
  `max_age=60`. Whoever logged in there within the last minute may not be asked.
  Without `auth_time` both are refused with a message of their own (`provider-without-login-time`); logging in works.
- The clocks agree within a minute.

## When a key of the provider is no longer to be trusted

The app keeps the signing keys in memory for up to 60 minutes. A new key is found at once, but one that the provider took back is
accepted until the keys are read again. When a key was stolen, change it at the provider and then **restart the app**: it keeps no
key on disk and reads them again at the next login. Sessions that were started with a false token go on; end them by disabling the account,
or by a password reset.

## Test against a real authentik

The CI job `authentik` logs people in through a real authentik on every pull request: the set-up above, a taken login name, groups and
roles, a step-up, linking an account, a changed client secret, and the login with a password while authentik is stopped. On your own machine it needs Docker
with the compose plugin, Python 3.11 and `openssl`, about 2 GB of memory and the free port 8443. It is no part of the development stack:

```sh
python3 scripts/ci/authentik_login.py prepare                     # secrets and a certificate for this run, in /secrets
docker compose -f compose.authentik.yml up --build --wait
python3 scripts/ci/authentik_login.py check                       # once for each start: the first login is part of it
docker compose -f compose.authentik.yml down --volumes
```

`docker/authentik/blueprints/provider.yaml` is the provider of this guide as an authentik blueprint. The containers have no way
out of the machine, and all their data is in memory.

## When a login fails

People see one message whatever is wrong with the answer of the provider. The log (target `stuffcloud::security`) has the reason:

| Reason | Look at |
|---|---|
| `provider_connect`, `provider_tls`, `provider_timeout` | the network, the certificate |
| `provider_not_local` | an issuer with `http`: its name does not stand for this machine |
| `provider_redirect`, `provider_status`, `provider_http`, `provider_too_large` | whether the issuer is the provider's |
| `issuer`, `answer_issuer` | the issuer, letter by letter |
| `algorithm` | the signing key of the provider |
| `invalid_client`, `unauthorized_client` | client id and secret: was the secret changed at the provider? People see that the provider is not available |
| `unsupported_grant_type`, `invalid_scope` | the grants and scopes the provider allows this client |
| `invalid_grant` | the redirect URI; a code that was used or is old |
| `audience` | whether the token is for this client alone |
| `expired`, `issued_at` | the clocks |
| `not_fresh` | whether the provider asks for a new login when a link or a step-up demands one |
| `no_auth_time` | the provider sends no `auth_time`: no account can be linked and no session confirmed until it does |
| `unknown_key`, `signature` | the signing key; new keys are read once a minute |
| `groups` | the claim: it must be a text or a list of texts |
| `settings_changed` | nothing: the settings were written while somebody logged in |

What is wrong with the provider or the set-up is an error in the log and never counts as a wrong password: the login with a password
goes on. After 21 such attempts an address waits, up to a minute, with its logins through the provider only.

`stuffcloud_auth_rejections_total` counts them by kind.
