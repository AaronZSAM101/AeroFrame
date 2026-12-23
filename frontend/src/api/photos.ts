import { CONFIG } from '../config';
import request, { getDesktopToken, setDesktopToken } from './instance';
import { encodePath } from '../utils/paths';
import type { AppConfig, Photo, SortKey } from '../types';

export interface PhotoListResult {
  photos: Photo[];
  scanErrors: number;
  scanTruncated: boolean;
  metadataPending: number;
}

export interface OcrRegResult {
  path: string;
  regs: string[];
  name_regs: string[];
  engine: string;
}

export const PhotosApi = {
  getConfig: async () => {
    const config = (await request.get<AppConfig>('/config', { _skipGlobalError: true })).data;
    setDesktopToken(config.desktopToken ?? null);
    return config;
  },

  getPhotos: async (sort: SortKey): Promise<PhotoListResult> => {
    const response = await request.get<Photo[]>('/photos', { params: { sort } });
    const scanErrors = Number(response.headers['x-scan-errors'] ?? 0) || 0;
    return {
      photos: Array.isArray(response.data) ? response.data : [],
      scanErrors,
      scanTruncated: response.headers['x-scan-truncated'] === '1',
      metadataPending: Number(response.headers['x-metadata-pending'] ?? 0) || 0,
    };
  },

  rememberWorkspace: async (workspace: 'finished' | 'culling') => request.post('/admin/workspace', { workspace }, { _skipGlobalError: true }),

  cancelFullSize: async (id: string) => fetch(`${CONFIG.BACKEND_URL}/raw/cancel`, {
    method: 'POST', keepalive: true,
    headers: { 'Content-Type': 'application/json', ...(getDesktopToken() ? { 'X-AeroFrame-Token': getDesktopToken()! } : {}) },
    body: JSON.stringify({ id }),
  }),

  getFolders: async () => (await request.get<string[]>('/folders')).data,

  refreshCaches: async () => (await request.post<{ ok: boolean }>('/cache/refresh')).data,

  getLens: async (subpath: string) =>
    (
      await request.get<{ lens_model?: string | null }>(
        `/exif/lens/${encodePath(subpath)}`,
        { _skipGlobalError: true },
      )
    ).data,

  // 机身文字识别机号：解码 + OCR 都在线程池里跑，慢盘上能到十几秒，
  // 单独放宽超时，别用全局 60s；失败原因（没装 tesseract / 识别不出来）由调用方呈现。
  ocrRegistration: async (path: string) =>
    (
      await request.post<OcrRegResult>(
        '/reg/ocr',
        { path },
        { timeout: 180000, _skipGlobalError: true },
      )
    ).data,
};
