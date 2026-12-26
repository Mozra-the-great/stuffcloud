### Added
- A text can become a site with files, and a site with files a text (#534). Its name, who may see it, its password and its end stay, and the old content is served until the new one is published. API:
  `POST .../{name}/text/to-files` makes the raw files the files of the site; `PUT .../{name}/text?replace_files=true` puts a text in the place of the files. A dry run says what goes. A file that is
  served with another type than plain text afterwards, such as a page or a script, needs `"accept_types": true` and the entity tag of the text. The edit link of a text ends with it. The pages for this come with #58.
