### Added
- Texts as sites (#51, ADR 0067): `PUT /api/v1/sites/{domain}/{name}/text` stores one or more files with source code, Markdown or plain
  text, renders their page and publishes it, all in one request, and `GET` returns the text for editing. It has an entity tag
  of its own, a dry run and `?lifetime=`. The limits of the account hold for it, and the copy of an account has its title and files.
  After an update of the renderer the app writes old pages again, a few in a minute; `meta.text.rewrite_failed_at` of a
  site says when that did not work. Admins see that a site is a text, not its title. What the bodies and the answers take in memory
  is bounded, and a client that is too slow is cut off. There are no web pages for it yet (#58).
