import { useRef, type PointerEvent } from 'react';

type StageEvent = PointerEvent<HTMLDivElement>;

// Defer displacement while a cold preview is waiting for its sensor dimensions.
export function useDeferredPan() {
  const pending = useRef<{ key: string; x: number; y: number } | null>(null);
  return pending;
}
export function usePhotoPan(key: string, onClick: (point: { x: number; y: number }) => void, pending: ReturnType<typeof useDeferredPan>, onPan?: () => void) {
  const drag = useRef<{ id: number; key: string; x: number; y: number; rx: number; ry: number; moved: boolean } | null>(null);
  const onPointerDown = (e: StageEvent) => {
    if (!e.isPrimary || e.button !== 0 || !(e.target as Element).closest('[data-zoom-image]')) return;
    e.preventDefault();
    drag.current = { id: e.pointerId, key, x: e.clientX, y: e.clientY, rx: 0, ry: 0, moved: false };
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const onPointerMove = (e: StageEvent) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId || d.key !== key) return;
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    if (!d.moved && Math.hypot(dx, dy) < 5) return;
    d.moved = true;
    d.x = e.clientX;
    d.y = e.clientY;
    e.preventDefault();
    e.currentTarget.classList.add('is-panning');
    if (pending.current?.key === key) {
      pending.current.x -= dx;
      pending.current.y -= dy;
      return;
    }
    // Carry fractional pixels across events, dropping overshoot at the edges.
    const el = e.currentTarget;
    const x = Math.max(0, Math.min(el.scrollWidth - el.clientWidth, el.scrollLeft + d.rx - dx));
    const y = Math.max(0, Math.min(el.scrollHeight - el.clientHeight, el.scrollTop + d.ry - dy));
    el.scrollTo(x, y);
    d.rx = x - el.scrollLeft;
    d.ry = y - el.scrollTop;
    onPan?.();
  };
  const end = (e: StageEvent) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    drag.current = null;
    e.currentTarget.classList.remove('is-panning');
    if (e.type !== 'pointerup' || d.moved || d.key !== key || Math.hypot(e.clientX - d.x, e.clientY - d.y) >= 5) return;
    const rect = e.currentTarget.querySelector('[data-zoom-image]')?.getBoundingClientRect();
    if (rect?.width && rect.height) onClick({ x: (d.x - rect.left) / rect.width, y: (d.y - rect.top) / rect.height });
  };
  return { onPointerDown, onPointerMove, onPointerUp: end, onPointerCancel: end, onLostPointerCapture: end };
}
