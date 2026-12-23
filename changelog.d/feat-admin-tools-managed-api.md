### Added
- An admin can switch tools off without a rebuild, API and command line: settings group `tools` with the list
  `disabled` (`/api/v1/settings/tools`, also in the bootstrap file). Only ids of tools are accepted. The web app does not
  read it yet; that comes with the pages for it (ADR 0038). `tools.config.json` stays and applies as well. (#39)
- `stuffcloud-app settings get|put|delete <group>`: every settings group on the host, with the documents, checks and
  audit rows of the API; the document is read from stdin. (#39)
