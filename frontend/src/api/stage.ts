import request from './instance';
import type { StageApplyResult, StagedOp, StagedRequest, TrashItem } from '../types';

const noStore = () => ({ params: { _: Date.now() } });

export const StageApi = {
  list: async () =>
    (await request.get<StagedOp[]>('/stage/list', noStore())).data,

  stage: async (body: StagedRequest) =>
    (await request.post<{ id?: string }>('/stage', body, { _skipGlobalError: true })).data,

  remove: async (id: string) =>
    request.post(`/stage/remove/${encodeURIComponent(id)}`, null, { _skipGlobalError: true }),

  clear: async () => request.post('/stage/clear', null, { _skipGlobalError: true }),

  progress: async () => (await request.get<number>('/stage/progress', noStore())).data,

  apply: async (ids: string[]) =>
    (await request.post<StageApplyResult>('/stage/apply', { ids }, { timeout: 0, _skipGlobalError: true })).data,

  listTrash: async () => (await request.get<TrashItem[]>('/trash/list', noStore())).data,

  pickFolder: async () => (await request.post<{ path: string | null }>('/admin/pick_folder', null, { timeout: 0 })).data,

  allowSetDir: async () =>
    (await request.get<{ allowed: boolean; nativePicker?: boolean }>('/admin/allow_set_dir', { _skipGlobalError: true })).data,

  setPhotosDir: async (path: string) =>
    (
      await request.post<{ ok: boolean; path?: string }>(
        '/admin/set_photos_dir',
        { path },
        { _skipGlobalError: true },
      )
    ).data,
};
