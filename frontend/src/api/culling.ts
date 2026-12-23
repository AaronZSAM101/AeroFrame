import request from './instance';
import type { CullTag } from '../types';

export type CullPatch = Partial<CullTag>;

// 评分/保留的按键可能连续触发。同一张照片的写入按顺序串行，
// 避免先发后到的请求把最后一次操作覆盖掉。
const queues = new Map<string, Promise<CullTag>>();

async function send(src: string, patch: CullPatch): Promise<CullTag> {
  const { data } = await request.post<CullTag>(
    '/cull',
    { src, ...patch },
    { _skipGlobalError: true },
  );
  return data;
}

export const CullingApi = {
  async flush(): Promise<void> {
    const results = await Promise.allSettled([...queues.values()]);
    const failure = results.find((result) => result.status === 'rejected');
    if (failure?.status === 'rejected') throw failure.reason;
  },

  update(src: string, patch: CullPatch): Promise<CullTag> {
    const previous = queues.get(src) ?? Promise.resolve<CullTag>({ rating: 0, keep: false });
    const next = previous.catch(() => undefined).then(() => send(src, patch));
    queues.set(src, next);
    void next.finally(() => {
      if (queues.get(src) === next) queues.delete(src);
    }).catch(() => {
      // 调用方负责提示失败；这里只清掉队列引用。
    });
    return next;
  },
};
