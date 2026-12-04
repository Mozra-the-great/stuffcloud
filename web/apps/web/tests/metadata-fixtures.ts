import { PDFDict, PDFDocument, PDFHexString, PDFName, PDFString } from 'pdf-lib';
import { realEngine } from './qpdf-helpers.ts';

/** A PDF full of things that describe it, made with pdf-lib, to be read, changed and stripped. */

export const SECRETS = {
  title: 'Board-Minutes-Title',
  author: 'Alice-Author-Name',
  subject: 'Subject-About-Layoffs',
  keywords: 'confidential-keyword',
  creator: 'Creator-App-Name',
  producer: 'Producer-Engine-Name',
  custom: 'Custom-Entry-Value',
  xmpOnly: 'XmpOnly-Secret-Value',
  private: 'Private-Data-Secret',
} as const;

export interface FixtureOptions {
  readonly info?: boolean;
  readonly xmp?: boolean | string;
  readonly privateData?: boolean;
  readonly id?: boolean;
  readonly signature?: boolean;
  readonly objectStreams?: boolean;
  readonly pages?: number;
}

/** The XMP an Adobe program writes, with a property no field of the tool covers. */
export function sampleXmp(): string {
  const bom = String.fromCharCode(0xfeff);
  return [
    `<?xpacket begin="${bom}" id="W5M0MpCehiHzreSzNTczkc9d"?>`,
    '<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core">',
    '<rdf:RDF xmlns:rdf="urn:example:rdf">',
    '<rdf:Description rdf:about="" xmlns:dc="urn:example:dc" xmlns:xmp="urn:example:xmp" xmlns:pdf="urn:example:pdf" xmlns:ex="urn:example:ex" xmp:CreatorTool="Creator-App-Name" pdf:Producer="Producer-Engine-Name">',
    '<dc:format>application/pdf</dc:format>',
    '<dc:title><rdf:Alt><rdf:li xml:lang="x-default">Board-Minutes-Title</rdf:li></rdf:Alt></dc:title>',
    '<dc:creator><rdf:Seq><rdf:li>Alice-Author-Name</rdf:li><rdf:li>Bob</rdf:li></rdf:Seq></dc:creator>',
    `<ex:Secret>${SECRETS.xmpOnly}</ex:Secret>`,
    '</rdf:Description>',
    '</rdf:RDF>',
    '</x:xmpmeta>',
    `<?xpacket end="w"?>`,
  ].join('\n');
}

export async function makeDescribedPdf(
  options: FixtureOptions = {},
): Promise<Uint8Array<ArrayBuffer>> {
  const {
    info = true,
    xmp = true,
    privateData = true,
    id = true,
    signature = false,
    objectStreams = false,
    pages = 2,
  } = options;
  const document = await PDFDocument.create({ updateMetadata: false });
  const { context } = document;
  for (let page = 0; page < pages; page += 1) {
    document.addPage([200 + page, 200]);
  }
  if (info) {
    document.setTitle(SECRETS.title);
    document.setAuthor(SECRETS.author);
    document.setSubject(SECRETS.subject);
    document.setKeywords([SECRETS.keywords]);
    document.setCreator(SECRETS.creator);
    document.setProducer(SECRETS.producer);
    const infoDict = context.lookup(context.trailerInfo.Info, PDFDict);
    infoDict.set(PDFName.of('CreationDate'), PDFString.of("D:20240503142210+02'00'"));
    infoDict.set(PDFName.of('ModDate'), PDFString.of('D:20240504'));
    infoDict.set(PDFName.of('Company'), PDFString.of(SECRETS.custom));
  }
  if (xmp !== false) {
    const packet = typeof xmp === 'string' ? xmp : sampleXmp();
    const stream = context.stream(packet, { Type: 'Metadata', Subtype: 'XML' });
    document.catalog.set(PDFName.of('Metadata'), context.register(stream));
  }
  if (privateData) {
    const secret = context.register(context.stream(SECRETS.private));
    const piece = context.obj({
      App: { LastModified: PDFString.of('D:20240101'), Private: secret },
    });
    document.catalog.set(PDFName.of('PieceInfo'), context.register(piece));
    document.getPage(0).node.set(PDFName.of('PieceInfo'), piece);
  }
  if (id) {
    context.trailerInfo.ID = context.obj([
      PDFHexString.of('0123456789ABCDEF0123456789ABCDEF'),
      PDFHexString.of('FEDCBA9876543210FEDCBA9876543210'),
    ]);
  }
  if (signature) {
    const sig = context.register(
      context.obj({ Type: 'Sig', Filter: 'Adobe.PPKLite', ByteRange: [0, 10, 20, 30] }),
    );
    document.catalog.set(PDFName.of('SigDict'), sig);
  }
  return new Uint8Array(await document.save({ useObjectStreams: objectStreams }));
}

/** Every object of a PDF written out as text (qpdf in QDF mode: object streams opened, streams decoded): what a program that digs finds. */
export async function dig(bytes: Uint8Array): Promise<string> {
  const module = await realEngine().load();
  module.FS.writeFile('/in.pdf', bytes);
  const { status } = module.run([
    '--qdf',
    '--object-streams=disable',
    '--decode-level=all',
    '/in.pdf',
    '/out.pdf',
  ]);
  if (status !== 0 && status !== 3) {
    throw new Error(`qpdf could not open the file (status ${String(status)})`);
  }
  return Buffer.from(module.FS.readFile('/out.pdf')).toString('latin1');
}

/** Whether `text` holds `secret` as it stands or as the UTF-16 hex string pdf-lib writes for text. */
export function mentions(text: string, secret: string): boolean {
  const hex = Array.from(secret, (char) =>
    (char.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, '0'),
  ).join('');
  return text.includes(secret) || text.toUpperCase().includes(hex);
}
