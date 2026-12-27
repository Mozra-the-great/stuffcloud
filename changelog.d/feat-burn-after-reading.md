### Added
- A text can be one that is read once (#53): the site asks first, the text is there for the first visitor who confirms, and it is gone for good after that. Looking at the address, as programs do that make a
  preview, uses nothing up. It works while the app is stopped, together with a password, and of many visitors at the same moment one gets it. API: `once` in `PUT .../{name}/text`; the owner sees when it was
  read (`read_at`), and nothing about who. An edit link of the text ends with it. The switch in the web app comes with #58.
- `STUFFCLOUD_EDGE_MARKS_DIR` for `app` and `edge`: a directory in which `edge` notes which texts were read (#53, docs/EDGE.md). Without it nobody can set `once`.
- When the app cannot know which texts were read, because an older database was put back or its file for `edge` is gone, nobody gets the unread ones, and nothing is deleted (#53). `stuffcloud-app site settle-texts read|unread`, or
  `POST /api/v1/admin/texts/presume-read` and `.../confirm-unread`, say what they are. Metrics: `stuffcloud_read_once_texts_unknown`, `stuffcloud_read_once_marks_unread`.

### Changed
- `PUT .../{name}/text` needs the field `once` (#53). It is an error to leave it out, as with every other field, so a client that does not know it cannot make a text for everybody of one that can be read once.
