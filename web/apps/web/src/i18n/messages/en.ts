import type { Message } from '../types.ts';

/**
 * English catalogue and the source of the message keys: `MessageKey` is derived from it, every
 * other locale must provide exactly these keys (checked by the compiler and by tests/i18n.test.ts,
 * which also fails on unused keys, placeholder mismatches and wrong plural forms).
 * Keys are `area.name`; `{name}` is a placeholder, plural messages read `{count}`.
 */
export const en = {
  'skip.toContent': 'Skip to content',

  'nav.main': 'Main',
  'nav.tools': 'Tools',
  'nav.account': 'Account',
  'nav.menu': 'Menu',

  'search.open': 'Search tools',
  'search.title': 'Search tools',
  'search.label': 'Search',
  'search.close': 'Close',
  'search.results': 'Search results',
  'search.none': 'No tools found',
  'search.count': { one: '{count} tool found', other: '{count} tools found' },

  'language.label': 'Language',

  'footer.tagline': 'GPL-3.0 · no trackers',
  'footer.source': 'Source',
  'footer.privacy': 'Privacy',
  'footer.imprint': 'Imprint',

  'offline.title': 'No connection',
  'offline.hint': 'Tools you already opened keep working.',
  'offline.back': 'Connection is back',

  'status.loading': 'Loading page',
  'status.navigated': 'Navigated to {title}',
  'toast.region': 'Notifications',
  'toast.dismiss': 'Dismiss',

  'home.title': 'Your stuff, in your cloud.',
  'home.openTools': 'Open the tools',

  'tools.title': 'Tools',
  'tools.categories': 'Categories',
  'tools.all': 'All',
  'tools.empty': 'No tools yet',
  'tools.count': { one: '{count} tool', other: '{count} tools' },

  'tool.localOnly': 'Your files stay in this browser. Nothing is uploaded.',
  'tool.unsupported': 'This browser cannot run this tool. Missing: {features}.',
  'capability.wasm': 'WebAssembly',
  'capability.webcrypto': 'Web Crypto (needs a secure connection)',
  'capability.worker': 'Web Workers',

  'category.pdf': 'PDF',
  'category.image': 'Images',
  'category.convert': 'Convert',
  'category.parse': 'Parse',
  'category.network': 'Network',
  'category.text': 'Text',
  'category.extra': 'Extras',

  'notFound.title': 'Nothing here',
  'notFound.home': 'Go to stuffcloud',

  'error.title': 'Something went wrong',
  'error.retry': 'Try again',

  'tool.pdf-merge.name': 'Merge PDFs',
  'tool.pdf-merge.description':
    'Combine several PDFs into one, in the order you choose. Bookmarks and form fields are not carried over.',
  'tool.pdf-merge.keywords': 'pdf merge combine join append concatenate',

  'tool.pdf-split.name': 'Split PDF',
  'tool.pdf-split.description':
    'Cut a PDF into several files: by page ranges, every N pages or a selection of pages. Bookmarks and form fields are not carried over.',
  'tool.pdf-split.keywords': 'pdf split divide extract separate pages ranges',

  'tool.pdf-pages.name': 'Rotate, delete, reorder PDF pages',
  'tool.pdf-pages.description':
    'Turn, delete and reorder the pages of a PDF, with undo. Bookmarks and form fields are not carried over.',
  'tool.pdf-pages.keywords': 'pdf rotate turn delete remove reorder sort move pages',

  'tool.images-to-pdf.name': 'Images to PDF',
  'tool.images-to-pdf.description':
    'Put JPEG, PNG, WebP, GIF and BMP images into one PDF, one image per page, in the order you choose. Pick the page size (A4, Letter or the size of each image), the margin and the orientation. A JPEG goes into the file without being recompressed and without its metadata (location, camera); the turn stored in a photo is respected.',
  'tool.images-to-pdf.keywords':
    'images to pdf jpg jpeg png webp gif bmp photo picture scan convert combine album',
  'tool.pdf-to-images.name': 'PDF to images',
  'tool.pdf-to-images.description':
    'Turn the pages of a PDF into PNG, JPG or WebP images. Choose the resolution and the pages; several images come as one ZIP. Pages are drawn on a white ground.',
  'tool.pdf-to-images.keywords':
    'pdf to images png jpg jpeg webp picture convert export pages screenshot dpi zip',
  'tool.pdf-protect.name': 'Protect PDF',
  'tool.pdf-protect.description':
    'Add a password to a PDF, or remove one you know. AES-256 encryption, with optional limits on printing, copying and editing. The file is never uploaded.',
  'tool.pdf-protect.keywords':
    'pdf password protect encrypt decrypt unlock lock remove security aes permissions restrictions',
  'tool.pdf-metadata.name': 'PDF metadata',
  'tool.pdf-metadata.description':
    'See what a PDF says about itself: title, author, program, dates, XMP block and private data. Edit these entries or remove all of them. The file is never uploaded.',
  'tool.pdf-metadata.keywords':
    'pdf metadata properties title author subject keywords xmp info strip remove clean privacy anonymise edit',
  'tool.pdf-compress.name': 'Compress PDF',
  'tool.pdf-compress.description':
    'Make a PDF smaller: the pictures in it are reduced to the resolution they are shown at and saved again, with three strengths from best quality to smallest file. The file is never uploaded.',
  'tool.pdf-compress.keywords':
    'pdf compress reduce shrink smaller size scan scanned email attachment optimise optimize dpi jpeg',
  'tool.image-edit.name': 'Resize, crop, rotate images',
  'tool.image-edit.description':
    'Make pictures smaller or larger, cut out the part you want, turn and flip them. One image or many at once (many come as one ZIP). JPEG, PNG, WebP, GIF and BMP go in; PNG, JPG and WebP come out. The pictures are edited in your browser, and the saved files carry no metadata such as location or camera.',
  'tool.image-edit.keywords':
    'image picture photo resize scale crop rotate turn flip mirror shrink enlarge jpg jpeg png webp gif bmp batch zip',
  'tool.image-convert.name': 'Convert and compress images',
  'tool.image-convert.description':
    'Save pictures as PNG, JPG, WebP or AVIF, make the files smaller, and drop everything the camera or phone wrote into them: location, device, time and colour profile. One picture or many at once (many come as one ZIP), with the size before and after and a picture of what changed. Everything happens in your browser.',
  'tool.image-convert.keywords':
    'image picture photo convert converter compress compression optimize optimise shrink smaller file size reduce png jpg jpeg webp avif exif gps metadata strip remove privacy clean anonymise batch zip',
  'tool.color.name': 'Colour picker',
  'tool.color.description':
    'Pick a colour and copy it as HEX, RGB, HSL, OKLCH or CMYK. Check the contrast of two colours and take a palette from an image.',
  'tool.color.keywords': 'color colour hex rgb hsl oklch cmyk contrast wcag palette picker',
  'tool.unit-converter.name': 'Unit converter',
  'tool.unit-converter.description':
    'Convert length, mass, temperature, data, time, speed, area and volume. Search for a unit and set the precision.',
  'tool.unit-converter.keywords':
    'convert conversion unit length mass weight temperature data bytes time speed area volume metric imperial',
  'tool.copied': 'Copied {value}',
  'tool.copy': 'Copy',
  'tool.download': 'Download',
  'tool.downloadStarted': 'Download started',
  'tool.downloadFailed': 'Could not save the file.',
  'tool.copyFailed': 'Could not copy. Select the text and copy it by hand.',

  'tool.cron.name': 'CRON expression',
  'tool.cron.description':
    'Check a CRON expression (5, 6 or 7 fields), read it in plain language and see when it runs next, in any time zone.',
  'tool.cron.keywords':
    'cron crontab schedule expression quartz explain next run times time zone scheduler',
  'tool.user-agent.name': 'User-agent parser',
  'tool.user-agent.description':
    'Break a user-agent string into browser, engine, operating system and device, or read your own.',
  'tool.user-agent.keywords': 'user agent useragent ua browser os device engine parser bot crawler',

  'tool.hash.name': 'Hash and checksum',
  'tool.hash.description':
    'Calculate SHA-1, SHA-256, SHA-384 and SHA-512 of a text or a file of any size, and compare the result with a checksum you were given.',
  'tool.hash.keywords':
    'hash checksum sha sha1 sha256 sha384 sha512 digest file integrity verify download compare',

  'tool.jwt.name': 'JWT decoder',
  'tool.jwt.description':
    'Read the header and payload of a JSON Web Token, see when it expires, and check its signature with a key you paste. The token never leaves your browser.',
  'tool.jwt.keywords':
    'jwt json web token decode decoder claims header payload signature verify hmac rsa ecdsa bearer exp',

  'tool.timestamp.name': 'Timestamp converter',
  'tool.timestamp.description':
    'Turn epoch seconds or milliseconds into a readable date, or an ISO 8601 date into an epoch number, in any time zone.',
  'tool.timestamp.keywords':
    'timestamp epoch unix time seconds milliseconds iso 8601 date time zone utc convert datetime',

  'tool.url.name': 'URL encoder and parser',
  'tool.url.description':
    'Percent-encode or decode text for use in a URL, and break a URL into its scheme, host, path, query parameters and fragment.',
  'tool.url.keywords':
    'url uri encode decode percent escape query string parameters parse host path fragment urlencode',

  'tool.regex.name': 'Regex tester',
  'tool.regex.description':
    'Try a regular expression on your own text: see every match and group, set the flags, and read the pattern explained part by part. A pattern that runs away is stopped.',
  'tool.regex.keywords':
    'regex regexp regular expression pattern match groups flags test explain lookahead backtracking',

  'tool.password.name': 'Password generator',
  'tool.password.description':
    'Make strong random passwords with your browser’s secure random number generator, and see how many bits of entropy they have.',
  'tool.password.keywords':
    'password generator random secure strong entropy passphrase symbols characters length',

  'tool.json-yaml-xml.name': 'JSON, YAML and XML converter',
  'tool.json-yaml-xml.description':
    'Convert between JSON, YAML and XML in your browser. When a document is wrong you see where and why. Choose the indentation, sort the keys, and let a large document convert in the background.',
  'tool.json-yaml-xml.keywords':
    'json yaml yml xml convert converter transform translate attributes document format',

  'tool.json-formatter.name': 'JSON formatter and validator',
  'tool.json-formatter.description':
    'Format, validate and minify JSON, sort its keys and find the path of any value. Comments and JSON5 are accepted on input, and every error comes with its line and column.',
  'tool.json-formatter.keywords':
    'json format formatter pretty print beautify validate validator minify minifier sort keys path json5 comments lint',

  'tool.base64.name': 'Base64 encoder and decoder',
  'tool.base64.description':
    'Encode text or a file to Base64 and decode it back: the URL-safe alphabet, no padding, line breaks and data URIs are all there. Everything happens in your browser; a file is never uploaded.',
  'tool.base64.keywords':
    'base64 encode decode encoder decoder data uri url safe mime pem binary file text convert',

  'tool.markdown.name': 'Markdown preview',
  'tool.markdown.description':
    'Write Markdown and see it rendered next to it, with GitHub tables, task lists and strikethrough. The result is cleaned of scripts and never loads a picture from the internet. Copy it as HTML.',
  'tool.markdown.keywords':
    'markdown md preview render html github gfm table task list readme sanitize copy',

  'tool.sql-formatter.name': 'SQL formatter',
  'tool.sql-formatter.description':
    'Lay out SQL so it can be read: one clause to a line, the keywords in the case you like, nested queries indented. Pick a dialect, or write it all on one line again.',
  'tool.sql-formatter.keywords':
    'sql format formatter beautify pretty print minify query select postgres postgresql mysql sqlite oracle sql server t-sql keywords uppercase',

  'tool.lorem.name': 'Lorem ipsum generator',
  'tool.lorem.description':
    'Make placeholder text for a layout: words, sentences or paragraphs, with the classic opening if you like.',
  'tool.lorem.keywords':
    'lorem ipsum placeholder dummy text filler paragraphs sentences words generator',

  'tool.uuid.name': 'UUID generator',
  'tool.uuid.description':
    'Make random UUIDs (version 4) or sortable ones with a time stamp (version 7), as many as you need at once.',
  'tool.uuid.keywords':
    'uuid guid generator random v4 v7 unique identifier bulk timestamp sortable',

  'tool.qr.name': 'QR code generator',
  'tool.qr.description':
    'Make a QR code for text, a link, a Wi-Fi login or a contact card, as PNG or SVG. Every code is scan-tested before you can download it.',
  'tool.qr.keywords':
    'qr code generator wifi wlan vcard contact url link text png svg scan barcode',

  'tool.diff.name': 'Text diff',
  'tool.diff.description':
    'Compare two texts line by line or word by word, side by side or inline, and see exactly what changed.',
  'tool.diff.keywords':
    'diff compare difference changes text lines words side by side inline merge',

  'tool.textops.name': 'Text tools',
  'tool.textops.description':
    'Change case, sort, remove duplicate lines, trim, number lines, find and replace (also with regex), make slugs and count characters, words and lines.',
  'tool.textops.keywords':
    'text tools case upper lower camel snake kebab sort lines dedupe duplicates trim line numbers find replace regex slug slugify count characters words',

  'tool.subnet.name': 'Subnet calculator',
  'tool.subnet.description':
    'Work out the network, broadcast address, host range and masks of an IPv4 or IPv6 network, split it into subnets, summarise networks and ranges, and check whether an address is inside a network.',
  'tool.subnet.keywords':
    'subnet calculator cidr ipv4 ipv6 netmask wildcard mask broadcast prefix network range host split summarise summarize supernet aggregate contains mapped',

  'tool.mac.name': 'MAC address',
  'tool.mac.description':
    'Read a MAC address in any spelling and write it in the others, see whether it is unicast or multicast and universally or locally administered, and get its OUI prefix. Vendor names come only from IEEE lists that you load yourself.',
  'tool.mac.keywords':
    'mac address ethernet oui vendor lookup eui-48 eui-64 multicast unicast locally administered universal format colon dash cisco ieee manufacturer',

  'tool.image-background.name': 'Remove image background',
  'tool.image-background.description':
    'Cut the background out of a picture and save the subject as a transparent PNG. A small AI model does the work in your browser; the first cut downloads it once, and your picture is never uploaded.',
  'tool.image-background.keywords':
    'remove background cut out cutout transparent png subject matting ai model u2net onnx photo remover clear backdrop isolate',

  'tool.image-pixelate.name': 'Pixel art filter',
  'tool.image-pixelate.description':
    'Turn a picture into pixel art: choose how many blocks it is made of, limit the colours and dither if you like, and save the result as a PNG. The same picture and settings always give the same result.',
  'tool.image-pixelate.keywords':
    'pixel art pixelate pixelise retro 8-bit sprite dither dithering palette colours limit blocks mosaic low resolution png floyd steinberg bayer',
} as const satisfies Readonly<Record<string, Message>>;

export type MessageKey = keyof typeof en;
