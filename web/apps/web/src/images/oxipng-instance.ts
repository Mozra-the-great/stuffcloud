/**
 * One instance of oxipng's WebAssembly module and the call that optimises a PNG with it. The
 * wasm-bindgen glue that ships with `@jsquash/oxipng` keeps ONE instance for the whole worker (its
 * `initSync` returns early once it ran), so the memory of a 25 MP picture would stay for good and an
 * instance that trapped would be used again. This is the small part of that glue that `optimise` needs
 * (the module's `optimise` export, its allocator and the one import it asks for), bound to an instance
 * of its own: the converter makes a new one for every picture and lets it go (ADR 0021).
 */

/** What an instance of the module exports, as far as the call needs it. */
interface OxipngExports {
  readonly memory: WebAssembly.Memory;
  readonly __wbindgen_add_to_stack_pointer: (by: number) => number;
  readonly __wbindgen_malloc: (size: number, align: number) => number;
  readonly __wbindgen_free: (pointer: number, size: number, align: number) => void;
  readonly optimise: (
    returnAt: number,
    pointer: number,
    length: number,
    level: number,
    interlace: number,
    optimiseAlpha: number,
  ) => void;
}

/** One instance of the module. */
export interface OxipngInstance {
  readonly optimise: (
    data: Uint8Array,
    level: number,
    interlace: boolean,
    optimiseAlpha: boolean,
  ) => Uint8Array<ArrayBuffer>;
}

/** The module is not the one this code was written for (a package update changed its exports). */
export class OxipngModuleError extends Error {
  constructor() {
    super('the PNG optimiser module does not have the expected exports');
    this.name = 'OxipngModuleError';
  }
}

function exportsOf(instance: WebAssembly.Instance): OxipngExports {
  const found: Record<string, unknown> = { ...instance.exports };
  const { memory } = found;
  if (
    !(memory instanceof WebAssembly.Memory) ||
    typeof found['__wbindgen_add_to_stack_pointer'] !== 'function' ||
    typeof found['__wbindgen_malloc'] !== 'function' ||
    typeof found['__wbindgen_free'] !== 'function' ||
    typeof found['optimise'] !== 'function'
  ) {
    throw new OxipngModuleError();
  }
  // The checks above are the proof of the type: the module is the one of the package.
  return found as unknown as OxipngExports;
}

/** A new instance of the compiled module, with a memory of its own. */
export function instantiateOxipng(module: WebAssembly.Module): OxipngInstance {
  const instance = new WebAssembly.Instance(module, {
    wbg: {
      // The module reports a failure by naming it: a text in its memory.
      __wbindgen_throw: (pointer: number, length: number): never => {
        // `bound` exists by the time the module runs: it is made right after the instance.
        const text = new Uint8Array(bound.memory.buffer, pointer >>> 0, length);
        throw new Error(new TextDecoder().decode(text));
      },
    },
  });
  const bound = exportsOf(instance);
  return {
    optimise: (data, level, interlace, optimiseAlpha) => {
      // Sixteen bytes of the module's stack hold the answer: where it is and how long.
      const returnAt = bound.__wbindgen_add_to_stack_pointer(-16);
      try {
        const pointer = bound.__wbindgen_malloc(data.length, 1) >>> 0;
        // The memory may have grown during the call above: the view is taken after it.
        new Uint8Array(bound.memory.buffer).set(data, pointer);
        bound.optimise(
          returnAt,
          pointer,
          data.length,
          level,
          interlace ? 1 : 0,
          optimiseAlpha ? 1 : 0,
        );
        const answer = new Int32Array(bound.memory.buffer, returnAt, 2);
        const start = (answer[0] ?? 0) >>> 0;
        const length = answer[1] ?? 0;
        const out = new Uint8Array(bound.memory.buffer, start, length).slice();
        bound.__wbindgen_free(start, length, 1);
        return out;
      } finally {
        bound.__wbindgen_add_to_stack_pointer(16);
      }
    },
  };
}
