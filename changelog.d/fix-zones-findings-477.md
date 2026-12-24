### Changed
- The chosen name of a deleted site is held for 90 days only when the site was published at least 24 hours before; otherwise everybody can
  have it at once. So accounts that take names and are deleted again block none. A name that its owner takes back keeps the hold it had
  (ADR 0055). (#477)
- A held name counts for the limit of its account only while a zone has its site base, because nobody could see or release it otherwise. (#477)
### Fixed
- A wrong clock at the first start after a move of the app no longer ends the hold of its former address, nor makes it last for years. (#477)
- A start that fails, for example with a mistyped address, holds no address of the app any more. (#477)
- When a stored settings document cannot be read, the log no longer quotes from it, and the answer to the write that replaces it names every
  unknown field and shows no value that may be a secret. The start reports every such group about sites, not only the first one. (#477)
