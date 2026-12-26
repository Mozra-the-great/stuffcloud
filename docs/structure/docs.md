# `docs/` and `changelog.d/`

- `changelog.d/`: one changelog fragment per PR, collected into `CHANGELOG.md` at a release; its `README.md`: format and
  rules
- `docs/ACCESSIBILITY.md`: a11y gate, keyboard map
- `docs/ACCOUNT-DATA.md`: what is stored about an account, table by table; a test compares it
- `docs/adr/`: architecture decision records
- `docs/api/openapi.json`: generated from `app`
- `docs/api/permissions.md`: generated from the permission matrix and the routes
- `docs/api/problems.md`: the problem types
- `docs/CONNECTIONS.md`: operator guide of slow clients: what the reverse proxy does and what `app` does
- `docs/design/`: frozen reference
- `docs/EDGE.md`: operator guide of sites with a password
- `docs/OIDC.md`: operator guide of single sign-on
- `docs/PERFORMANCE.md`: budgets and Lighthouse gate
- `docs/PRIVACY-AND-LEGAL.md`: what an operator has to do for the privacy page and the imprint
- `docs/security/auth.md`: threat model of the login and the accounts, OWASP ASVS level 2, what is open and what is accepted
- `docs/security/edge-review.md`: what a review of `edge` looks at
- `docs/security/hosting.md`: threat model, header sets and content-type table; a change there changes code and tests in
  the same PR
- `docs/SPEC.md`: the specification
- `docs/structure/`: this folder
- `docs/TEMPLATE-SETUP.md`: how the repository was set up from its template
- `docs/THIRD-PARTY-ASSETS.md`: WASM, models, fonts and data files
- `docs/THIRD-PARTY.md`: generated
