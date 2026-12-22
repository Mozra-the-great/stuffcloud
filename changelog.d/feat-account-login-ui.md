### Added

- Sign-in in the web app (part 1 of #141, [ADR 0028](docs/adr/0028-session-in-the-browser.md)): the pages **Sign in** (`/login`) and **Account** (`/account`) and
  a link "Account" in the header. The login has the second step (authenticator code or recovery code, with the number of recovery codes left after one was used), one
  message for wrong credentials, the wait from `Retry-After` when there were too many attempts, and a message when the server does not answer. "Sign out" and "Sign out
  everywhere" check a `401` with `GET /auth/session` and repeat while there is still a session. The session store drops answers that are older than the latest login, rotation or
  sign-out. The session is read on the account pages only: the tools send nothing new and work without the API, and the shell script grows by about 0.5 KiB gzip (budget unchanged; 16 tool script budgets rise by 1 KiB because shared chunks split, `docs/PERFORMANCE.md`). After the login the app goes
  only to paths of its own. In the end-to-end suite account pages may call a mocked API (fixture `api`); a tool page that does still fails the test. `E2E_PORT` gives a local run
  its own port. (#141)
