import { useEffect, useRef, useState } from 'react';
import { PhotosApi } from '../api/photos';
import type { Photo } from '../types';
import { fullSizeUrl, isRawPhoto, viewerUrl } from '../utils/paths';

const MAX_BYTES = 64 * 1024 * 1024;
interface CachedSource { url: string; size: number }

/** Load RAW sensor development on demand, retaining the preview until it is ready. */
export function useFullSizeSource(
  photo: Photo | null,
  previous: Photo | undefined,
  next: Photo | undefined,
  enabled: boolean,
) {
  const cache = useRef(new Map<string, CachedSource>());
  const [loaded, setLoaded] = useState<{ key: string; url: string } | null>(null);
  const [state, setState] = useState<{ key: string; status: 'loading' | 'ready' | 'error' } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const key = photo && isRawPhoto(photo) ? fullSizeUrl(photo) : '';
  const previousKey = previous && isRawPhoto(previous) ? fullSizeUrl(previous) : '';
  const nextKey = next && isRawPhoto(next) ? fullSizeUrl(next) : '';

  useEffect(() => {
    const sources = cache.current;
    return () => {
      for (const source of sources.values()) URL.revokeObjectURL(source.url);
      sources.clear();
    };
  }, []);

  useEffect(() => {
    if (!enabled || !key) return;
    const controller = new AbortController();
    const sources = cache.current;
    const pending = new Set<string>();
    let prefetchTimer: ReturnType<typeof setTimeout> | undefined;
    const get = async (url: string): Promise<CachedSource> => {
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
        if (!response.ok) throw new Error(`RAW ${response.status}`);
        blob = await response.blob();
      } finally { pending.delete(id); }
      // Decode before switching the visible source, including streamed worker failures.
      const result = { url: URL.createObjectURL(blob), size: blob.size };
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
        if (oldKey === key) continue;
        sources.delete(oldKey);
        URL.revokeObjectURL(old.url);
        bytes -= old.size;
      }
      return result;
    };
    setState({ key, status: 'loading' });
    void get(key).then((source) => {
      if (controller.signal.aborted) return;
      setLoaded({ key, url: source.url });
      setState({ key, status: 'ready' });
      // Foreground decoding completes before prefetching either neighbor.
      prefetchTimer = setTimeout(() => {
        void (async () => {
          for (const nearby of [nextKey, previousKey]) {
            if (controller.signal.aborted) break;
            if (nearby && nearby !== key) {
              try { await get(nearby); } catch { /* Prefetch is optional. */ }
            }
          }
        })();
      }, 250);
    }).catch(() => {
      if (!controller.signal.aborted) setState({ key, status: 'error' });
    });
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
  }, [key, previousKey, nextKey, enabled, attempt]);

  return {
    src: enabled && loaded?.key === key ? loaded.url : photo ? viewerUrl(photo) : undefined,
    status: enabled && state?.key === key ? state.status : null,
    retry: () => setAttempt((value) => value + 1),
  };
}
