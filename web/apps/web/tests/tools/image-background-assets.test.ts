import { createHash } from 'node:crypto';
import { readFileSync, statSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { describe, expect, it } from 'vitest';
import {
  DOWNLOAD_BYTES,
  DOWNLOAD_GZIP_BYTES,
  MODEL_BYTES,
  RUNTIME_BYTES,
} from '../../src/tools/image-background/limits.ts';
import { appRoot, readRepoFile } from '../helpers.ts';
import { bytesOf, MODEL_PATH, RUNTIME_PATH } from '../model-helpers.ts';

/**
 * The two files the background remover downloads (ADR 0024) are pinned: the sizes in `limits.ts`,
 * the SHA-256 and the versions in the register of `docs/THIRD-PARTY-ASSETS.md`, the licence text next to the
 * model. A new model or a new runtime changes all of them on purpose, in one pull request.
 */

const sha256 = (path: string): string => createHash('sha256').update(bytesOf(path)).digest('hex');
const grouped = (size: number): string => String(size).replace(/(\d)(?=(\d{3})+$)/g, '$1 ');

function row(name: string): string {
  const found = readRepoFile('docs/THIRD-PARTY-ASSETS.md')
    .split('\n')
    .find((line) => line.startsWith(`| \`${name}\``));
  expect(found, `${name} has no row in docs/THIRD-PARTY-ASSETS.md`).toBeDefined();
  return found ?? '';
}

describe('the pinned sizes', () => {
  it('are the sizes of the model in the repository and of the runtime in the installed package', () => {
    expect(MODEL_BYTES).toBe(statSync(MODEL_PATH).size);
    expect(RUNTIME_BYTES).toBe(statSync(RUNTIME_PATH).size);
    expect(DOWNLOAD_BYTES).toBe(MODEL_BYTES + RUNTIME_BYTES);
  });

  it('give the download the page announces: more than the gzip size of both files and at most 5 % more', () => {
    // Level 9 gzip is what the budget rule measures.
    const gz = (path: string): number => gzipSync(bytesOf(path), { level: 9 }).length;
    const sum = gz(MODEL_PATH) + gz(RUNTIME_PATH);
    expect(DOWNLOAD_GZIP_BYTES).toBeGreaterThan(sum);
    expect(DOWNLOAD_GZIP_BYTES).toBeLessThanOrEqual(sum * 1.05);
  });
});

describe('the register', () => {
  it('has a row for the model with the SHA-256, the size, the licence and the source', () => {
    const line = row('u2netp.onnx');
    expect(line).toContain(sha256(MODEL_PATH));
    expect(line).toContain(grouped(MODEL_BYTES));
    expect(line).toContain('Apache-2.0');
    expect(line).toContain('https://github.com/xuebinqin/U-2-Net');
    expect(line).toContain('model weights');
  });

  it('has a row for the runtime with the SHA-256, the size and the package version', () => {
    const line = row('ort-wasm-simd-threaded.wasm');
    expect(line).toContain(sha256(RUNTIME_PATH));
    expect(line).toContain(grouped(RUNTIME_BYTES));
    expect(line).toContain('onnxruntime-web@1.31.1');
  });

  it('pins the runtime package exactly, and the installed one is the one the row names', () => {
    const manifest = JSON.parse(readFileSync(`${appRoot}/package.json`, 'utf8')) as {
      dependencies: Record<string, string>;
    };
    expect(manifest.dependencies['onnxruntime-web']).toBe('1.31.1');
    const installed = JSON.parse(
      readFileSync(`${appRoot}/node_modules/onnxruntime-web/package.json`, 'utf8'),
    ) as { version: string; license: string };
    expect(installed.version).toBe('1.31.1');
    expect(installed.license).toBe('MIT');
  });

  it('keeps the licence text of the model next to it, as the Apache-2.0 asks for redistribution', () => {
    const text = readFileSync(`${appRoot}/src/assets/models/LICENSE-u2net-apache-2.0.txt`, 'utf8');
    expect(text).toContain('Apache License');
    expect(text).toContain('Version 2.0, January 2004');
    expect(text).toContain('TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION');
  });

  it('marks the model as binary, so no line-ending conversion can change its hash', () => {
    expect(readRepoFile('.gitattributes')).toMatch(/^\*\.onnx\s+binary$/m);
  });
});
