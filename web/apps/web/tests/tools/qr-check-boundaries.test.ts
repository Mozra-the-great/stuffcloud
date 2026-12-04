import { beforeEach, describe, expect, it, vi } from 'vitest';
import { decodeScene } from '../../src/tools/qr/check.ts';
import type { Scene } from '../../src/tools/qr/scene.ts';

// The picture the reader gets (issue #162, StrykerJS survivors): at least 3 pixels per module, and
// as many as bring it to 480 pixels a side. The reader itself is replaced to see what it is given.

const asked: { width: number; height: number; options: unknown }[] = [];

vi.mock('jsqr', () => ({
  default: (_rgba: unknown, width: number, height: number, options: unknown) => {
    asked.push({ width, height, options });
    return null;
  },
}));

beforeEach(() => {
  asked.length = 0;
});

function sceneOfSide(side: number): Scene {
  return {
    side,
    layers: [{ color: '#ffffff', rects: [{ x: 0, y: 0, width: side, height: side }] }],
  };
}

describe('decodeScene', () => {
  it.each([
    [10, 48],
    [21, 23],
    [29, 17],
    [100, 5],
    [120, 4],
    [159, 4],
    [160, 3],
    [185, 3],
    [480, 3],
  ])('shows a scene of %i modules at %i pixels a module', (side, scale) => {
    expect(decodeScene(sceneOfSide(side))).toBeUndefined();
    expect(asked).toEqual([
      { width: side * scale, height: side * scale, options: { inversionAttempts: 'dontInvert' } },
    ]);
  });
});
