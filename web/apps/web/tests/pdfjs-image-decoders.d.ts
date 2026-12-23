// pdf.js ships its picture decoders as plain JavaScript without declarations: what the tests use of them.
declare module 'pdfjs-dist/legacy/image_decoders/pdf.image_decoders.mjs' {
  interface CcittOptions {
    readonly K: number;
    readonly EndOfLine: boolean;
    readonly EncodedByteAlign: boolean;
    readonly BlackIs1: boolean;
    readonly Columns: number;
    readonly Rows: number;
  }
  interface DecoderOptions {
    readonly useWasm: boolean;
    readonly useWorkerFetch: boolean;
    readonly wasmUrl: string;
    readonly getHandler: () => {
      readonly sendWithPromise: (
        action: string,
        request: { readonly filename: string },
      ) => Promise<Uint8Array>;
    };
  }
  export const JpxImage: {
    setOptions(options: DecoderOptions): void;
    readonly instance: {
      decode(
        bytes: Uint8Array,
        options: { readonly numComponents: number },
      ): Promise<ArrayLike<number>>;
    };
  };
  export class JpegImage {
    readonly width: number;
    readonly height: number;
    readonly numComponents: number;
    parse(bytes: Uint8Array): void;
    getData(options: { readonly width: number; readonly height: number }): Uint8ClampedArray;
  }
  export const Jbig2Image: {
    readonly instance: {
      decode(
        bytes: Uint8Array,
        width: number,
        height: number,
        globals: Uint8Array | null,
        ccitt?: CcittOptions,
      ): Promise<ArrayLike<number>>;
    };
  };
}
