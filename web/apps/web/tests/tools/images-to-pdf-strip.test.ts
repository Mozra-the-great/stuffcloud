import { describe, expect, it } from 'vitest';
import { sniffImage } from '../../src/tools/images-to-pdf/sniff.ts';
import { stripJpeg } from '../../src/tools/images-to-pdf/strip.ts';
import { bytes, orientationExif, segment, u16 } from '../image-fixtures.ts';

const SOI = bytes(0xff, 0xd8);
const EOI = bytes(0xff, 0xd9);

// A frame of 30 x 20 pixels with three components, as `jpeg()` writes it.
const SOF = segment(0xc0, bytes(8, [0, 20], [0, 30], 3, [1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]));
const DQT = segment(0xdb, bytes(0, new Uint8Array(64).fill(7)));
const DHT = segment(0xc4, bytes(0x00, new Uint8Array(16), [1, 2, 3]));
const DRI = segment(0xdd, bytes(0, 4));
const ADOBE = segment(0xee, bytes('Adobe', [0, 100, 0, 0, 0, 0, 1]));
const SOS = segment(0xda, bytes(3, [1, 0, 2, 0x11, 3, 0x11], [0, 63, 0]));

/** The picture data, with a stuffed zero, a restart marker and bytes that look like markers inside. */
const ENTROPY = bytes(0x12, 0xff, 0x00, 0x34, 0xff, 0xd0, 0x56, 0xff, 0x00);

const SECRETS = {
  jfif: segment(0xe0, bytes('JFIF', 0, [1, 1, 0, 0, 1, 0, 1, 1, 1], 'THUMBNAIL')),
  exif: segment(0xe1, bytes('Exif', 0, 0, 'GPSLatitude=52.5N')),
  xmp: segment(0xe1, bytes('http://ns.adobe.com/xap/1.0/', 0, '<x:xmpmeta>owner</x:xmpmeta>')),
  icc: segment(0xe2, bytes('ICC_PROFILE', 0, 'profile')),
  iptc: segment(0xed, bytes('Photoshop 3.0', 0, 'caption')),
  other: segment(0xef, bytes('APP15 data')),
  comment: segment(0xfe, bytes('written by my camera')),
};

function text(file: Uint8Array): string {
  return Buffer.from(file).toString('latin1');
}

describe('stripJpeg', () => {
  it('keeps the tables, the frame, the Adobe segment and the scan, and drops every other segment', () => {
    const input = bytes(
      SOI,
      SECRETS.jfif,
      SECRETS.exif,
      SECRETS.xmp,
      SECRETS.icc,
      SECRETS.iptc,
      SECRETS.other,
      SECRETS.comment,
      DQT,
      SOF,
      DHT,
      DRI,
      ADOBE,
      SOS,
      ENTROPY,
      EOI,
    );
    const output = stripJpeg(input);
    expect([...output]).toEqual([...bytes(SOI, DQT, SOF, DHT, DRI, ADOBE, SOS, ENTROPY, EOI)]);
    for (const secret of [
      'GPSLatitude',
      'THUMBNAIL',
      'owner',
      'ICC_PROFILE',
      'Photoshop',
      'camera',
      'JFIF',
    ]) {
      expect(text(output)).not.toContain(secret);
    }
    // What is left is a picture of the same size.
    expect(sniffImage(output)).toMatchObject({
      format: 'jpeg',
      width: 30,
      height: 20,
      channels: 3,
    });
  });

  it('drops everything after the end of the picture', () => {
    const input = bytes(
      SOI,
      DQT,
      SOF,
      DHT,
      SOS,
      ENTROPY,
      EOI,
      'Exif GPS trailing bytes',
      EOI,
      SECRETS.exif,
    );
    const output = stripJpeg(input);
    expect([...output]).toEqual([...bytes(SOI, DQT, SOF, DHT, SOS, ENTROPY, EOI)]);
  });

  it('drops the orientation too: the page carries the turn', () => {
    const input = bytes(SOI, segment(0xe1, orientationExif(6)), DQT, SOF, DHT, SOS, ENTROPY, EOI);
    expect(sniffImage(input)?.orientation).toBe(6);
    expect(sniffImage(stripJpeg(input))?.orientation).toBe(1);
  });

  it('keeps every scan of a progressive picture and the tables between them', () => {
    const second = bytes(0x77, 0xff, 0xd7, 0x88);
    const input = bytes(
      SOI,
      DQT,
      segment(0xc2, bytes(8, [0, 20], [0, 30], 1, [1, 0x11, 0])),
      DHT,
      SOS,
      ENTROPY,
      SECRETS.comment,
      DHT,
      SOS,
      second,
      EOI,
    );
    const output = stripJpeg(input);
    expect([...output]).toEqual([
      ...bytes(
        SOI,
        DQT,
        segment(0xc2, bytes(8, [0, 20], [0, 30], 1, [1, 0x11, 0])),
        DHT,
        SOS,
        ENTROPY,
        DHT,
        SOS,
        second,
        EOI,
      ),
    ]);
  });

  it('skips fill bytes and markers without a length between segments', () => {
    const input = bytes(
      SOI,
      0xff,
      0xff,
      DQT,
      [0xff, 0x01],
      [0xff, 0xd3],
      SOF,
      [0xff, 0xd8],
      SOS,
      ENTROPY,
      EOI,
    );
    expect([...stripJpeg(input)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
  });

  it('keeps fill bytes in front of the end marker as part of the data, and ends the data at the first real marker', () => {
    const data = bytes(1, 2, 0xff);
    const input = bytes(SOI, DQT, SOF, SOS, data, 0xff, 0xd9);
    expect([...stripJpeg(input)]).toEqual([...bytes(SOI, DQT, SOF, SOS, data, EOI)]);
  });

  it('finishes a file that is cut off in its picture data', () => {
    const cut = bytes(SOI, DQT, SOF, SOS, 0x12, 0x34, 0x56);
    expect([...stripJpeg(cut)]).toEqual([...bytes(SOI, DQT, SOF, SOS, 0x12, 0x34, 0x56, EOI)]);
    const lone = bytes(SOI, DQT, SOF, SOS, 0x12, 0xff);
    expect([...stripJpeg(lone)]).toEqual([...bytes(SOI, DQT, SOF, SOS, 0x12, 0xff, EOI)]);
    const empty = bytes(SOI, DQT, SOF, SOS);
    expect([...stripJpeg(empty)]).toEqual([...bytes(SOI, DQT, SOF, SOS, EOI)]);
  });

  it('stops at a segment that runs past the end and keeps what came before it', () => {
    const broken = bytes(SOI, DQT, SOF, SOS, ENTROPY, 0xff, 0xdb, [0, 99], 'xx');
    expect([...stripJpeg(broken)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
    const tiny = bytes(SOI, DQT, SOF, SOS, ENTROPY, 0xff, 0xdb, [0, 1], 'xx');
    expect([...stripJpeg(tiny)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
    // A marker at the very end, with no room for its length.
    const bare = bytes(SOI, DQT, SOF, SOS, ENTROPY, 0xff, 0xdb);
    expect([...stripJpeg(bare)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
    // The smallest legal segment (length 2, no data) is passed over.
    const small = bytes(SOI, bytes(0xff, 0xe0, [0, 2]), DQT, SOF, SOS, ENTROPY, EOI);
    expect([...stripJpeg(small)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
  });

  it('refuses a file with no picture data', () => {
    expect(() => stripJpeg(bytes(SOI, DQT, SOF, EOI))).toThrow('the JPEG has no picture data');
    expect(() => stripJpeg(bytes(SOI))).toThrow('no picture data');
    expect(() => stripJpeg(bytes(SOI, DQT, 'not a marker'))).toThrow('no picture data');
  });

  it('reads a view into a larger buffer and returns a buffer of its own', () => {
    const file = bytes(SOI, SECRETS.exif, DQT, SOF, SOS, ENTROPY, EOI);
    const padded = new Uint8Array(file.length + 6);
    padded.set(file, 3);
    const output = stripJpeg(padded.subarray(3, 3 + file.length));
    expect([...output]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
    expect(output.buffer.byteLength).toBe(output.length);
  });
});

describe('stripJpeg: the edges', () => {
  it('passes the first restart marker as a marker without a length', () => {
    const input = bytes(SOI, 0xff, 0xd0, DQT, SOF, SOS, ENTROPY, EOI);
    expect([...stripJpeg(input)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
  });

  it('drops a table that is no table of a decoder between two scans, and keeps the ones that are', () => {
    const arithmetic = segment(0xcc, bytes(0, 0));
    const input = bytes(SOI, DQT, SOF, SOS, ENTROPY, arithmetic, DHT, SOS, ENTROPY, EOI);
    expect([...stripJpeg(input)]).toEqual([
      ...bytes(SOI, DQT, SOF, SOS, ENTROPY, DHT, SOS, ENTROPY, EOI),
    ]);
  });

  it('keeps a segment that ends exactly at the end of the file', () => {
    const empty = bytes(0xff, 0xdb, [0, 2]);
    const input = bytes(SOI, DQT, SOF, SOS, ENTROPY, empty);
    expect([...stripJpeg(input)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, empty, EOI)]);
  });

  it('keeps nothing that comes after the end marker, whatever it looks like', () => {
    const after = bytes([0x00, 0x02], SOS, ENTROPY, DHT);
    const input = bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI, after);
    expect([...stripJpeg(input)]).toEqual([...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI)]);
  });

  it('does not take a segment whose length runs a few bytes past the end', () => {
    for (const missing of [1, 2, 3, 4]) {
      // The length field says 12; the file holds 12 - missing bytes from the length field on.
      const data = new Uint8Array(12 - 2 - missing).fill(9);
      const input = bytes(SOI, DQT, SOF, SOS, ENTROPY, 0xff, 0xdb, u16(12), data);
      expect([...stripJpeg(input)], `${String(missing)} bytes missing`).toEqual([
        ...bytes(SOI, DQT, SOF, SOS, ENTROPY, EOI),
      ]);
    }
    // With nothing missing the segment is whole and kept.
    const whole = bytes(0xff, 0xdb, u16(12), new Uint8Array(10).fill(9));
    expect([...stripJpeg(bytes(SOI, DQT, SOF, SOS, ENTROPY, whole))]).toEqual([
      ...bytes(SOI, DQT, SOF, SOS, ENTROPY, whole, EOI),
    ]);
  });
});

describe('stripJpeg: bytes that are no marker', () => {
  it('stops at a byte that should start a marker and is none, and so finds no picture', () => {
    // A byte pair that would read as a segment of length 2 if it were taken for a marker.
    const input = bytes(SOI, DQT, [0x00, 0x7a, 0x00, 0x02], SOF, SOS, ENTROPY, EOI);
    expect(() => stripJpeg(input)).toThrow('no picture data');
  });
});
