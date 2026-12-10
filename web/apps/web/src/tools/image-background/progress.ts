import { STEPS } from './limits.ts';

/**
 * What a progress message of a cut means (`cut.ts`): the total is `STEPS`, or `STEPS` and the bytes of
 * the download when the model still has to be loaded. The first step (the picture read) comes before
 * the download, so a download of `n` bytes reads `completed = 1 + n`.
 */
export type Phase =
  | { readonly phase: 'download'; readonly loaded: number; readonly of: number }
  | { readonly phase: 'finding' | 'cutting' | 'saving' | 'done' };

export function describeProgress(completed: number, total: number): Phase {
  const download = total - STEPS;
  const step = completed - download;
  if (step < 1) {
    return { phase: 'download', loaded: Math.max(0, completed - 1), of: download };
  }
  switch (step) {
    case 1:
      return { phase: 'finding' };
    case 2:
      return { phase: 'cutting' };
    case 3:
      return { phase: 'saving' };
    default:
      return { phase: 'done' };
  }
}
