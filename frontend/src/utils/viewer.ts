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
