import { describe, expect, it } from 'vitest';
import { imagePixels, previewSide, relativePoint } from './viewer';

describe('viewer geometry', () => {
  it('chooses a bounded preview using both axes and display density', () => {
    expect(previewSide(1280, 800, 1)).toBe(1440);
    expect(previewSide(900, 1600, 1)).toBe(1920);
    expect(previewSide(1280, 800, 2)).toBe(2400);
  });
  it('uses full-size dimensions for matching previews without stretching a rotated or cropped photo', () => {
    const exif = { image_width: 6720, image_height: 4480 };
    expect(imagePixels(1620, 1080, exif)).toEqual({ width: 6720, height: 4480 });
    expect(imagePixels(1080, 1620, exif)).toEqual({ width: 1080, height: 1620 });
    expect(imagePixels(6720, 4480, exif)).toEqual({ width: 6720, height: 4480 });
  });
  it('keeps the same feature when the source resolution changes', () => {
    const x = relativePoint(800, 400, 800, 1600);
    expect(x).toBe(0.75);
    expect(x * 6400 - 400).toBe(4400);
    expect(relativePoint(0, 400, 800, 600)).toBe(0.5);
    expect(relativePoint(0, 0, 800, 600)).toBe(0);
  });
});
