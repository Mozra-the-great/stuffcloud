# Web app: account pages and admin area

## `web/apps/web/src/account`

Login, second step, registration, password reset and change, account page. Nothing here imports `src/admin` (a test
checks it), and a tool never imports anything from here. The `.ts` files are mutated like `src/tools`.

- `amount.ts`: an amount of storage for people, with 1000 as the step
- `answers.ts`: the shape of the answers of the API
- `ceremony.ts`: what every passkey ceremony shares: sign-in and step-up
- `changes.ts`: the writes of registration, password reset and password change
- `code.ts`: what people type as a code
- `failure.ts`: what the page says about a request that failed
- `focus.ts`: gives the focus back after a piece of work
- `fragment.ts`: the secret of a link leaves the address first, ADR 0030
- `new-password.ts`: what is wrong with a new password
- `offers.ts`: what the instance offers a visitor
- `outcomes.ts`: the fields that the server refused
- `pages/`: the pages of login, registration and password, the account page
- `passkey-text.ts`: passkeys: what went wrong and what to do next
- `passkey.ts`: passkeys: sign-in and step-up
- `PasskeyOffer.svelte`: the button or the reason there is none
- `paths.ts`: the addresses of the account pages
- `session.ts`: the session store on the API client; read only on these pages, ADR 0028
- `sign-in-changes.ts`: the last changes to the login, as the account page shows them
- `sites.ts`: all own sites, page by page, for every page that needs them
- `step-up.ts`: the confirmation of an older session, shared
- `wait.ts`: a wait in the unit people think in
- `webauthn.ts`: passkeys: the browser prompt and byte conversion

### Folders

- `anonymous/`: the page `/upload` for sites and texts without an account, #54, ADR 0085
- `anonymous/Anonymous.svelte`: the page: what is possible, a new site, opening one with its key
- `anonymous/chosen.ts`: what was chosen, as the files of a site
- `anonymous/key.ts`: what it asks the API; `KeyClient` is the only place that holds a key
- `anonymous/keyed-site.svelte.ts`: the state of one site: an upload that can go on, and every change
- `anonymous/Lifetime.svelte`: the choice of the end
- `anonymous/Site.svelte`: the part for one site
- `anonymous/texts.ts`: what it says about a site and a refusal
- `anonymous/unzip.ts`: takes an archive apart in the browser
- `data/`: the page `/account/data`, the copy and the deletion of the account, #41, and the question that the admin area
  shares
- `desk/`: what every page with a list shares
- `desk/Ask.svelte`: the question
- `desk/desk.svelte.ts`: its state (what an answer that changed nothing says, lost answers, focus)
- `desk/DeskFrame.svelte`: the frame
- `desk/lists.ts`: reading a list and why a write changed nothing
- `desk/Once.svelte`: a link or secret shown once
- `desk/Step.svelte`: one step
- `factor-needed/`: what an account reads that needs a second factor and has none (ADR 0077), or is
  locked for it (ADR 0080)
- `passkeys/`: the page `/account/passkeys`
- `provider/`: the sign-in through a provider
- `provider/links.ts`, `provider/Links.svelte`: the page `/account/provider`
- `provider/Return.svelte`: the page `/login/oidc`
- `provider/trip-mark.ts`: the entry of the trip in the storage of the tab, which the shell ends
- `provider/trip.ts`: the way there and back
- `second-factor/`: set-up, recovery codes, turning off, with the QR code of `src/tools/qr`, #347
- `sessions/`: the page `/account/sessions`, where the owner is signed in, #512, ADR 0075
- `sessions/Everywhere.svelte`: signing out everywhere, next to every step of the page
- `sessions/sessions.ts`: what it asks the API
- `texts/`: the edit links of texts, #51, ADR 0069
- `texts/draft.svelte.ts`, `texts/TextFields.svelte`: the form of a text, for `/upload` too
- `texts/Edit.svelte`: the page `/edit` of whoever has a link
- `texts/linked.ts`: reading and saving a text with a link
- `texts/Texts.svelte`: the page `/account/texts`, the own texts and their links
- `texts/texts.ts`: what it asks the API
- `tokens/`: the page `/account/tokens` of the own API tokens (#418) and what the admin area shares with it
- `tokens/token-form.ts`: rights in words, which a role can give
- `tokens/TokenDesk.svelte`: the list of tokens with its steps
- `tokens/tokens.ts`: `TokenApi`: whose tokens
- `upload/`: the page `/account/upload`, a folder or an archive as the new version of an own site, #52, ADR 0065
- `upload/bundle.ts`, `upload/bundle-worker.ts`, `upload/runner.ts`: the files as one ZIP archive, made in a worker
- `upload/carry.ts`: the way of a large body to the server, with its progress
- `upload/check.ts`: what is wrong before anything is sent
- `upload/PickFiles.svelte`: the choice of files, a folder or an archive, for `/upload` too
- `upload/picked.ts`: what was picked or dropped, as files with their paths
- `upload/site-upload.svelte.ts`: the state of an upload: lost answers, cancelling, publishing
- `upload/site.ts`: what it asks the API
- `upload/SiteUpload.svelte`: the part for one site, for #58 too
- `upload/texts.ts`: what it says about files that the server does not take
- `upload/Upload.svelte`: the page
- `usage/`: the page `/account/usage`, what the own sites use, #50

## `web/apps/web/src/admin`

The admin area, #39. The pages with a list are built on `src/account/desk` and `src/account/tokens`. A new page is also
added to `ACCOUNT_PAGES` of the e2e privacy check. Mutated like `src/tools`, never imported by a tool.

- `actor.ts`: who acted
- `Admin.svelte`: the frame
- `audit.ts`: the audit log and the names of its actions (a test compares them with the Rust sources: a new action needs
  a name there)
- `compare.ts`, `Differences.svelte`: what differs between two versions of a settings group
- `filters.ts`, `Finder.svelte`: the filters of a long list, closed at first
- `groups.ts`: describes the settings groups
- `held-names.ts`: the held names of a zone
- `hosting-moves.ts`: how many sites a change of a zone or role takes the right from or gives it back to; ADR 0078
- `legal.ts`: describes the group `legal`
- `limits.ts`, `limits/`: the limits of one account
- `links.ts`: invitations and reset links
- `oidc.ts`: describes the group `oidc`
- `pages.ts`, `pages/`: the pages, each a lazy chunk
- `people.ts`: the accounts of persons
- `reports.ts`, `reports/`: what visitors reported about sites, and the blocked ones, for moderators too, #55, ADR 0082
- `resources.ts`: the roles and login names of accounts
- `secret-field.ts`: where a secret comes from
- `secrets.ts`: the state of the stored secrets
- `service-accounts.ts`: the accounts of programs
- `settings.ts`: reads and writes a settings group with ETag, dry run and conflict
- `SettingsForm.svelte`: the one form for all settings groups
- `sign-in.ts`: accounts that sign in through the provider only: the state in the list, and the change with
  what goes (ADR 0081)
- `smtp.ts`: describes the group `smtp`
- `tokens.ts`: the tokens of one or of all accounts
- `tools.ts`: the tool switches
- `usage.ts`: what all accounts use, and the disk
- `zones.ts`, `zones/`: the zones (#46)
