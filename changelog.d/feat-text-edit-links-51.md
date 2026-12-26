### Added
- Edit links of texts (#51): the owner of a text can make a link with which somebody without an account changes its title and files, and nothing else. It is shown
  once and stored hashed, and it can be replaced and withdrawn at any time. It works while the text is online. API: `POST` and `DELETE .../{name}/text/edit-link` for the owner,
  `GET` and `PUT /api/v1/edit-link/text` with `Authorization: EditLink <secret>` for whoever has it.
- The pages `/account/texts`, for the links of the own texts, and `/edit`, for whoever has one (#51).
- `stuffcloud-app site set-edit-link <id>` and `site remove-edit-link <id>` (#51).

### Fixed
- ADR 0067 said that every row of the memory table for texts comes from several runs (#51). Those for 4000 and 6000 come from one run each.
