// Request a small set of physical pixel sizes so cache entries survive minor resizes.
export function previewSide(width: number, height: number, density: number) {
  const edge = Math.max(width, height) * density;
  return edge <= 1440 ? 1440 : edge <= 1920 ? 1920 : 2400;
}

export function relativePoint(scroll: number, anchor: number, viewport: number, content: number) {
  if (!content) return 0.5;
  const margin = Math.max(0, (viewport - content) / 2);
  return Math.max(0, Math.min(1, (scroll + anchor - margin) / content));
}

// A preview occupies the final photo's footprint while its full-size pixels load.
export function imagePixels(width: number, height: number, exif?: { image_width: number | null; image_height: number | null }) {
  const w = exif?.image_width;
  const h = exif?.image_height;
  if (w && h && w <= 20000 && h <= 20000 && w * h <= 80000000 && w > width && h > height &&
      Math.abs(w * height / (width * h) - 1) < 0.02) return { width: w, height: h };
  return { width, height };
}
