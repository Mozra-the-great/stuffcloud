# Privacy and legal pages: what an operator has to do

stuffcloud brings a privacy page (`/privacy`) and an imprint page (`/imprint`). **Both are a template and no legal advice.** What
your server has to say depends on where you are, who uses it and what else runs on it. Nobody but you, or a lawyer you ask, can
decide that.

The privacy page describes what the software does. It does not know your web server, your backups or your mail provider.
Decision and limits: [ADR 0044](adr/0044-privacy-and-legal-pages.md).

## Checklist

Before others use the server:

- [ ] Read `/privacy` in both languages and check that it fits your set-up.
- [ ] Fill in who runs the server, and an address for reports of misuse that somebody reads.
- [ ] If the internet can open sites here: decide who deals with reports, and say on the imprint how long that takes at the most ([EDGE.md](EDGE.md#dealing-with-them)).
- [ ] Write the additions to the privacy page, in German and English, about what stuffcloud cannot know:
  - [ ] the log of the reverse proxy: does it have IP addresses, and how long is it kept? Shorten or switch it off if you do not
        need it. The Caddyfile of stuffcloud is only an example here;
  - [ ] the log of stuffcloud (standard output): it has no IP addresses and no names, but your container runtime decides how long it stays;
  - [ ] backups: what is in them, where they are and when they are deleted. A deleted
        account lives on in an old backup, and a restored one brings it back ([what to do then](ACCOUNT-DATA.md#outside-the-tables));
  - [ ] the host, the mail provider and the provider of single sign-on, if somebody else runs them: who they are, and whether you need a contract with them;
  - [ ] the legal bases, the rights of the people and the authority they can turn to, if your law asks for that;
  - [ ] how somebody reaches you who wants a copy of their data or their account deleted (see below).
- [ ] Set the periods you need: `STUFFCLOUD_AUDIT_RETENTION_DAYS` (90 to 3650, 365 without it), `STUFFCLOUD_SESSION_IDLE_MINUTES`,
      `STUFFCLOUD_SESSION_ABSOLUTE_HOURS`. The privacy page shows the values of your server.
- [ ] Set up a key for stored secrets (`stuffcloud-app secrets generate-key`). Without one, the secrets of authenticator apps are stored
      in plain text.

Later:

- [ ] After an update, look into the changelog for changes to what is stored, and read `/privacy` again.
- [ ] Check now and then that the address for reports of misuse still works.

## When somebody asks for a copy or a deletion

Whoever can sign in does both on the page "Your data" (`/account/data`). For somebody who cannot, there is the host command
([ACCOUNT-DATA.md](ACCOUNT-DATA.md) has all ways, every table, and what a deletion does not reach):

```sh
stuffcloud-app user export <login>              # one JSON document, without the files of the sites
stuffcloud-app user delete <login> --dry-run    # what would go; without --dry-run it goes for good
```

While hosting is switched off, an account with files of sites is not deleted;
[what to do then](ACCOUNT-DATA.md#while-hosting-is-switched-off).

Check first that it is really the owner who asks. The host command sends no mail; a deletion on the page or over the API
sends a last one.

## Filling in the texts

In the admin area under "Imprint and privacy" (`/admin/legal`), which also lists what is still missing. Or without the
browser, as the settings group `legal`:

```sh
stuffcloud-app settings get legal
stuffcloud-app settings put legal < legal.json      # or PUT /api/v1/settings/legal, or the bootstrap file
```

```json
{
  "imprint": "Example Operator\n1 Example Street\nExample Town",
  "abuse_email": "abuse@example.com",
  "privacy_additions_en": "The web server keeps its log, with IP addresses, for 7 days.",
  "privacy_additions_de": "Der Webserver behält sein Protokoll mit IP-Adressen 7 Tage."
}
```

All four fields are required and may be empty. They are plain text: line breaks stay, markup is shown as it is written. The imprint has
at most 4000 characters, each addition 10,000. Everybody can read them, also without an account.

## Cookies, browser storage and why there is no banner

These are all of them. The tests fail when the app uses one that is not on the privacy page.

| Name | Kind | When | Until |
|---|---|---|---|
| `__Host-stuffcloud-session` | cookie, `HttpOnly`, `Secure`, `SameSite=Lax` | at the sign-in | sign-out, or the longest time of a session (7 days without other configuration) |
| `__Host-stuffcloud-csrf` | cookie, `HttpOnly`, `Secure`, `SameSite=Strict` | when somebody opens a page for signing in, registering, the account or administration, also without an account | the browser is closed |
| `__Host-stuffcloud-oidc` | cookie, `HttpOnly`, `Secure`, `SameSite=Strict` | when somebody begins to sign in through the provider | signed in, or 10 minutes (10 more for picking a login name) |
| `__Host-stuffcloud-site` | cookie, `HttpOnly`, `Secure`, `SameSite=Lax`, at the address of a site and never at that of the app | when somebody gives the password of that site | 12 hours, or another password |
| `stuffcloud.locale` | `localStorage` | when somebody picks a language | deleted in the browser |
| `stuffcloud.season-decorations` | `localStorage` | when somebody uses the switch of the decoration | deleted in the browser |
| `stuffcloud.tools-off` | `localStorage` | at the first visit | deleted in the browser |
| `stuffcloud.provider-trip` | `sessionStorage`: why the browser goes to the provider (sign in, link the account, confirm), and the page to go on to; after the way back, or when another page of the app is shown, only the word `over`, so that a page that is loaded again can tell it from one opened by a link; while the server links or confirms, also which of the two and the page to go on to | when somebody goes to the provider for one of these | the tab is closed |
| `stuffcloud-<build>` | cache of the service worker: the files of the app | at the first visit | the next version |

A consent banner asks for permission to store or read something that the visitor's request does not need. The facts here:

- The cookies serve the sign-in: one is the session, one protects forms against requests from other sites, and one ties a sign-in
  through the provider to the browser that began it. The tools
  set none.
- The entries in the browser are a setting the visitor made, why the browser goes to the provider and the page to go on to after that (then only that it is over, and while the server links or confirms which of the two), a list that shows the right tools at once, and the app's own files, so that
  it works without a network. The app does not send them to the server.
- Nothing identifies a visitor across visits or sites, nothing is counted, nobody else gets or reads anything, and no
  request goes to another server, except when somebody signs in through your provider.

From this the project concludes that there is nothing to ask consent for. That is its reasoning, not a guarantee: two entries (the list of
tools and the files of the app) are written without a click, and whether your law sees them as necessary is for you to decide. If
your own web server or something you add sets more cookies, this no longer holds.

## For developers

Whoever stores something new, or for another time, reads both languages of the privacy text (`web/apps/web/src/i18n/pages/legal.ts`)
again and changes the facts (`web/apps/web/src/legal/facts.json`) and the table above in the same PR.
