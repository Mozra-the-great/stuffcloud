/**
 * What the tool needs from qpdf compiled to WebAssembly (`@neslinesli93/qpdf-wasm`, ADR 0018): an
 * in-memory file system and a call that runs the command line of qpdf and answers with its exit
 * status (0 ok, 2 error, 3 done with warnings) and what it wrote to its error output. The real
 * module (wrapped in `load.ts`) and the fakes of the tests fit it.
 */
export interface QpdfModule {
  readonly run: (args: readonly string[]) => QpdfRun;
  readonly FS: {
    readonly writeFile: (path: string, data: Uint8Array) => void;
    readonly readFile: (path: string) => Uint8Array;
  };
}

/** What one run of qpdf did. */
export interface QpdfRun {
  /** The exit status: 0, 2 (error) or 3 (done, with warnings). */
  readonly status: number;
  /** What qpdf wrote to its error output during this run. */
  readonly errors: string;
}

/** Creates one instance of qpdf: its own memory and its own files, thrown away with the instance. */
export type QpdfLoader = (
  onProgress?: (loaded: number, total: number) => void,
) => Promise<QpdfModule>;

/** The exit status of qpdf for a file it could use (0), and for one it used with warnings (3). */
export function isDone(status: number): boolean {
  return status === 0 || status === 3;
}
