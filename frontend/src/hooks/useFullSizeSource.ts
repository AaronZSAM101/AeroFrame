import { useEffect, useRef, useState } from 'react';
import { PhotosApi } from '../api/photos';
import type { Photo } from '../types';
import { fullSizeUrl, isRawPhoto, viewerUrl } from '../utils/paths';

const MAX_BYTES = 64 * 1024 * 1024;
interface CachedSource { url: string; size: number; camera: boolean }

/** Prefer verified camera JPEGs and fall back to sensor development. */
export function useFullSizeSource(
  photo: Photo | null,
  ahead: Photo | undefined,
  side: number,
  enabled: boolean,
) {
  const cache = useRef(new Map<string, CachedSource>());
  const [loaded, setLoaded] = useState<{ key: string; url: string } | null>(null);
  const [state, setState] = useState<{ key: string; status: 'loading' | 'ready' | 'camera' | 'error' } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [rawKey, setRawKey] = useState('');
  const key = photo && isRawPhoto(photo) ? fullSizeUrl(photo) : '';
  const forceRaw = !!key && rawKey === key;
  const quick = photo ? viewerUrl(photo, 1440) : undefined;
  const detail = key && photo && side > 1440 ? viewerUrl(photo, side) : undefined;
  const [shown, setShown] = useState<{ url: string; edge: number } | null>(null);
  const [upgraded, setUpgraded] = useState<string>();
  // Draw the fast preview immediately. Only resize a larger JPEG once navigation settles.
  useEffect(() => {
    if (enabled || !detail || detail === upgraded || !shown || shown.url !== quick || shown.edge >= side) return;
    const image = new Image();
    let active = true;
    const timer = setTimeout(() => {
      image.fetchPriority = 'low';
      image.src = detail;
      void image.decode().then(() => {
        if (active && Math.max(image.naturalWidth, image.naturalHeight) > shown.edge) setUpgraded(detail);
      }).catch(() => { /* Keep the visible preview on failure. */ });
    }, 350);
    return () => {
      active = false;
      clearTimeout(timer);
      image.removeAttribute('src');
    };
  }, [quick, detail, shown, side, upgraded, enabled]);
  const aheadKey = ahead && isRawPhoto(ahead) ? fullSizeUrl(ahead) : '';
  const unavailable = useRef(new Set<string>());
  const navigation = useRef({ key: '', time: 0 });

  useEffect(() => { setRawKey(''); }, [key]);

  useEffect(() => {
    const sources = cache.current;
    return () => {
      for (const source of sources.values()) URL.revokeObjectURL(source.url);
      sources.clear();
    };
  }, []);

  useEffect(() => {
    if (!enabled || !key) return;
    const now = performance.now();
    const rapid = navigation.current.key !== '' && navigation.current.key !== key && now - navigation.current.time < 180;
    if (navigation.current.key !== key) navigation.current = { key, time: now };
    const controller = new AbortController();
    const sources = cache.current;
    const pending = new Set<string>();
    let prefetchTimer: ReturnType<typeof setTimeout> | undefined;
    const load = async (base: string, camera: boolean): Promise<CachedSource> => {
      const url = camera ? base + '&camera=true' : base;
      const cached = sources.get(url);
      if (cached) {
        sources.delete(url);
        sources.set(url, cached);
        return cached;
      }
      const id = Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, '0')).join('');
      pending.add(id);
      let blob: Blob;
      try {
        const response = await fetch(`${url}&request_id=${id}`, { signal: controller.signal });
        if (camera && response.status === 204) {
          const misses = unavailable.current;
          if (misses.size >= 100) misses.delete(misses.values().next().value!);
          misses.add(base);
        }
        if (!response.ok || response.status === 204) throw new Error(`RAW ${response.status}`);
        // 无 Content-Length 的流式响应直接 blob() 在 Chrome 中可能报 ERR_FAILED；先读完字节再构造 Blob。
        blob = new Blob([await response.arrayBuffer()], { type: 'image/jpeg' });
      } finally { pending.delete(id); }
      // Decode before switching the visible source, including streamed worker failures.
      const result = { url: URL.createObjectURL(blob), size: blob.size, camera };
      try {
        const image = new Image();
        image.src = result.url;
        await image.decode();
        if (controller.signal.aborted) throw new DOMException('Aborted', 'AbortError');
      } catch (error) {
        URL.revokeObjectURL(result.url);
        throw error;
      }
      sources.set(url, result);
      let bytes = [...sources.values()].reduce((sum, item) => sum + item.size, 0);
      for (const [oldKey, old] of sources) {
        if (sources.size <= 3 && bytes <= MAX_BYTES) break;
        if (oldKey === key || oldKey === key + '&camera=true') continue;
        sources.delete(oldKey);
        URL.revokeObjectURL(old.url);
        bytes -= old.size;
      }
      return result;
    };
    const getCurrent = async () => {
      if (!forceRaw && !unavailable.current.has(key)) {
        try { return await load(key, true); } catch (error) {
          if (controller.signal.aborted) throw error;
        }
      }
      return load(key, false);
    };
    setState({ key, status: 'loading' });
    const start = () => {
      void getCurrent().then((source) => {
        if (controller.signal.aborted) return;
        setLoaded({ key, url: source.url });
        setState({ key, status: source.camera ? 'camera' : 'ready' });
        // Background requests may only probe a camera JPEG. Sensor development is foreground-only.
        if (!aheadKey || aheadKey === key || unavailable.current.has(aheadKey)
          || sources.has(aheadKey) || sources.has(aheadKey + '&camera=true')) return;
        prefetchTimer = setTimeout(() => {
          void load(aheadKey, true).catch(() => { /* Optional camera JPEG. */ });
        }, rapid ? 750 : 400);
      }).catch(() => {
        if (!controller.signal.aborted) setState({ key, status: 'error' });
      });
    };
    const hit = sources.has(key + '&camera=true') || sources.has(key);
    if (rapid && !hit) prefetchTimer = setTimeout(start, 100);
    else start();
    const cancel = () => {
      for (const id of pending) void PhotosApi.cancelFullSize(id).catch(() => {});
      controller.abort();
      clearTimeout(prefetchTimer);
    };
    window.addEventListener('pagehide', cancel);
    return () => {
      window.removeEventListener('pagehide', cancel);
      cancel();
    };
  }, [key, aheadKey, enabled, attempt, forceRaw]);

  return {
    src: enabled && loaded?.key === key ? loaded.url : detail && upgraded === detail ? detail : quick,
    previewLoaded: (image: HTMLImageElement) => {
      if (key && quick && image.getAttribute('src') === quick) {
        setShown({ url: quick, edge: Math.max(image.naturalWidth, image.naturalHeight) });
      }
    },
    status: enabled && state?.key === key ? state.status : null,
    forceRaw,
    toggle: () => setRawKey(forceRaw ? '' : key),
    retry: () => setAttempt((value) => value + 1),
  };
}
