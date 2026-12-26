import { extendSelection, selectionKey } from '../utils/photoSelection';
import { useEffect, useMemo, useRef, useState } from 'react';
import { App, Button, Checkbox, Input, Select } from 'antd';
import { StageApi } from '../api/stage';
import { ReviewGrid, ReviewImage, details as detailsForPreview, type ReviewItem } from '../components/ReviewGrid';
import { useAppDispatch, useAppSelector } from '../store';
import { setStagedOps } from '../store/photosSlice';
import type { StageConflict, TrashItem } from '../types';
import { errorText, stageConflicts } from '../utils/errors';
import { splitSubpath, subpath } from '../utils/paths';
import { STAGED_KIND_LABEL } from '../utils/staged';
import { workspaceMode } from '../utils/workspace';
import '../styles/review.css';

export type ReviewMode = 'pending' | 'trash';
export function reviewLocation(): ReviewMode | null {
  if (location.hash === '#pending') return 'pending';
  if (location.hash === '#trash') return 'trash';
  return null;
}

interface Props {
  mode: ReviewMode;
  onSwitch: (mode: ReviewMode) => void;
  onClose: () => void;
  onReloadPhotos: () => void;
}

export function ReviewPage({ mode, onSwitch, onClose, onReloadPhotos }: Props) {
  const trash = mode === 'trash';
  const dispatch = useAppDispatch();
  const { message, modal } = App.useApp();
  const readOnly = useAppSelector(state => state.app.readOnly);
  const ops = useAppSelector(state => state.photos.stagedOps);
  const photos = useAppSelector(state => state.photos.photos);
  const [deleted, setDeleted] = useState<TrashItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [failure, setFailure] = useState('');
  const [conflicts, setConflicts] = useState<StageConflict[]>([]);
  const [progress, setProgress] = useState<{ label: string; done: number; total: number } | null>(null);
  const busy = useRef(false);
  const [category, setCategory] = useState('');
  const [folder, setFolder] = useState('');
  const [search, setSearch] = useState('');
  const [layout, setLayout] = useState<'grid' | 'list'>();
  const [width, setWidth] = useState(() => window.innerWidth < 540 ? 150 : 226);
  const [selection, setSelection] = useState(new Set<string>());
  const anchor = useRef('');
  const [preview, setPreview] = useState('');
  const [retry, setRetry] = useState(0);
  const locked = loading || !!progress;
  const back = workspaceMode === 'culling' ? '继续筛图' : '返回成片';

  useEffect(() => {
    const previous = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => { document.body.style.overflow = previous; };
  }, []);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setFailure('');
    Promise.all([StageApi.list(), trash ? StageApi.listTrash() : []]).then(([list, files]) => {
      if (!active) return;
      dispatch(setStagedOps(list));
      setDeleted(files);
    }).catch(error => { if (active) setFailure(errorText(error)); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [dispatch, trash, retry]);

  const queued = useMemo(() => new Set(ops.filter(op => op.kind === 'restore').map(op => op.src)), [ops]);
  const byPath = useMemo(() => new Map(photos.map(photo => [subpath(photo), photo])), [photos]);
  const items = useMemo<ReviewItem[]>(() => {
    if (trash) return deleted.map(file => {
      const src = '.trash/' + file.name;
      return { id: file.name, kind: 'restore' as const, src, dst: file.original,
        ...splitSubpath(file.original || file.name), queued: queued.has(src) };
    }).sort((a, b) => (a.dst || a.id).localeCompare(b.dst || b.id));
    return ops.map(op => ({
      ...op, ...splitSubpath(op.kind === 'restore' ? op.dst || op.src.slice(7) : op.src),
      photo: byPath.get(op.src), conflict: conflicts.some(c => c.src === op.src && c.dst === op.dst),
    }));
  }, [trash, deleted, ops, byPath, queued, conflicts]);
  const kinds = [...new Set(items.map(item => item.kind))];
  const folders = [...new Set(items.map(item => item.folder))].sort();
  const kind = kinds.find(k => k === category) || '';
  const query = search.trim().toLowerCase();
  const shown = items.filter(item => (!kind || item.kind === kind) && (!folder || item.folder === folder) &&
    (!query || (item.src + ' ' + (item.dst || '')).toLowerCase().includes(query)));
  const available = shown.filter(item => !item.queued);
  const chosen = available.filter(item => selection.has(item.id));
  const current = shown.findIndex(item => item.id === preview);
  const active = shown[current];
  const grid = layout ? layout === 'grid' : shown.every(item => ['delete', 'restore'].includes(item.kind));
  const filtered = shown.length !== items.length;
  const only = kinds.length === 1 ? kinds[0] : '';
  const action = only === 'delete' ? '将 ' + ops.length + ' 张移至回收站'
    : only === 'restore' ? '恢复 ' + ops.length + ' 张' : '执行全部 ' + ops.length + ' 项';

  function resetSelection(all = false) {
    anchor.current = '';
    setSelection(new Set(all ? available.map(item => item.id) : []));
  }

  function toggle(index: number, shift: boolean) {
    const item = shown[index];
    if (readOnly || locked || item.queued) return;
    if (shift) {
      const range = extendSelection(available.map(row => row.id), selection, anchor.current, item.id);
      anchor.current = range.anchor;
      setSelection(range.selected);
      return;
    }
    const next = new Set(selection);
    if (next.has(item.id)) next.delete(item.id);
    else next.add(item.id);
    anchor.current = item.id;
    setSelection(next);
  }

  async function change(targets: ReviewItem[]) {
    if (readOnly || busy.current || !targets.length) return;
    busy.current = true;
    const done = new Set<string>();
    let problem = '';
    try {
      const label = trash ? '加入待恢复' : '撤销操作';
      setProgress({ label, done: 0, total: targets.length });
      for (const item of targets) {
        try {
          if (trash) await StageApi.stage({ kind: 'restore', src: item.src, dst: item.dst || undefined });
          else await StageApi.remove(item.id);
          done.add(item.id);
        } catch (error) { problem ||= errorText(error); }
        if (targets.length > 1 && (done.size % 20 === 0 || done.size === targets.length)) setProgress({ label, done: done.size, total: targets.length });
      }
      dispatch(setStagedOps(await StageApi.list()));
      setSelection(new Set([...selection].filter(id => !done.has(id))));
      if (active && done.has(active.id)) setPreview(shown[current + 1]?.id || shown[current - 1]?.id || '');
      if (trash && done.size) message.success(done.size + ' 张已加入待处理，核对后恢复');
      if (problem) message.error((targets.length - done.size) + ' 项失败，' + problem);
    } catch (error) { setFailure(errorText(error)); }
    finally { busy.current = false; setProgress(null); }
  }

  async function apply() {
    if (readOnly || busy.current || filtered || !ops.length) return;
    busy.current = true;
    setProgress({ label: '正在执行', done: 0, total: ops.length });
    setConflicts([]);
    let running = true;
    const timer = window.setInterval(() => {
      void StageApi.progress().then(done => {
        if (running) setProgress(p => p && { ...p, done: Math.min(done, p.total) });
      }).catch(() => {});
    }, 400);
    try {
      const result = await StageApi.apply(ops.map(op => op.id));
      message.success('已完成 ' + result.applied + ' 项' + (result.pending ? '，剩余 ' + result.pending + ' 项' : ''));
      if (!result.pending && reviewLocation() === mode) onClose();
    } catch (error) {
      const found = stageConflicts(error);
      setConflicts(found);
      if (!found.length) message.error(errorText(error));
    } finally {
      running = false;
      window.clearInterval(timer);
      resetSelection();
      try { dispatch(setStagedOps(await StageApi.list())); } catch (error) { setFailure(errorText(error)); }
      onReloadPhotos();
      busy.current = false;
      setProgress(null);
    }
  }

  function navigate(delta: number) {
    const next = shown[current + delta];
    if (next) setPreview(next.id);
  }

  useEffect(() => {
    function key(event: KeyboardEvent) {
      if (document.querySelector('.ant-modal-confirm') ||
        (event.target as HTMLElement)?.closest('input[type=text],input[type=search],.ant-select')) return;
      if (!active && !locked && !readOnly) {
        const action = selectionKey(event, chosen.length > 0);
        if (action) {
          if (!event.repeat) resetSelection(action === 'all');
          return;
        }
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        if (!locked) { if (active) setPreview(''); else onClose(); }
      }
      if (!active || locked || event.metaKey || event.altKey || event.ctrlKey || event.isComposing) return;
      if (event.key === 'ArrowLeft') navigate(-1);
      if (event.key === 'ArrowRight') navigate(1);
      if (event.key === 'Backspace') {
        event.preventDefault();
        if (!trash && !event.repeat) void change([active]);
      }
    }
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  });

  const conflictCount = items.filter(item => item.conflict).length;
  return <main className="review-page" aria-label={trash ? '回收站' : '待处理'}>
    <div className="review-body" inert={!!active}>
    <header>
      <Button disabled={!!progress} onClick={onClose}>← {back}</Button>
      <h1>{trash ? '回收站' : '待处理'} <small>{loading ? '' : items.length}</small></h1>
      <Button className="review-switch" disabled={!!progress} onClick={() => onSwitch(trash ? 'pending' : 'trash')}>
        {trash ? '待处理（' + ops.length + '）' : '回收站'}
      </Button>
    </header>
    <div className="review-tools">
      {!readOnly && <Checkbox id={trash ? 'trash-all' : 'pending-all'} disabled={locked || !available.length}
        checked={!!available.length && chosen.length === available.length}
        indeterminate={!!chosen.length && chosen.length < available.length}
        onChange={e => resetSelection(e.target.checked)}>全选</Checkbox>}
      {!trash && kinds.length > 1 && <Select aria-label="操作类型" value={kind} disabled={locked}
        onChange={v => { setCategory(v); setLayout(undefined); resetSelection(); }}
        options={[{ value: '', label: '全部操作' }, ...kinds.map(k => ({ value: k,
          label: STAGED_KIND_LABEL[k] + ' · ' + items.filter(item => item.kind === k).length }))]} />}
      {(folders.length > 1 || folder) && <Select aria-label="文件夹" value={folder} disabled={locked}
        onChange={v => { setFolder(v); resetSelection(); }}
        options={[{ value: '', label: '全部文件夹' }, ...folders.filter(Boolean).map(f => ({ value: f, label: f }))]} />}
      <Input className="review-search" allowClear placeholder="搜索文件名或路径" value={search} disabled={locked}
        onChange={e => { setSearch(e.target.value); resetSelection(); }} />
      <div className="review-display">
        {grid && <input type="range" aria-label="缩略图大小" min={144} max={360} value={width} onChange={e => setWidth(+e.target.value)} />}
        <Button type={grid ? 'primary' : 'default'} onClick={() => setLayout('grid')}>缩略图</Button>
        <Button type={grid ? 'default' : 'primary'} onClick={() => setLayout('list')}>列表</Button>
      </div>
    </div>
    {!!conflictCount && <div className="review-warning" role="alert">有 {conflictCount} 项目标重名，已停止执行。可撤销冲突项或处理同名文件后重试。
      <Button disabled={locked} onClick={() => void change(items.filter(i => i.conflict))}>撤销冲突项</Button></div>}
    {failure ? <div className="review-empty">{failure} <Button onClick={() => setRetry(retry + 1)}>重新读取</Button></div>
      : loading || !shown.length ? <div className="review-empty">{loading ? '读取中…' : filtered ? '没有匹配的照片' : trash ? '回收站为空' : '暂无待处理操作'}</div>
      : <ReviewGrid key={[kind, folder, query].join('|')} items={shown} width={grid ? width : 0} trash={trash} locked={locked}
          readOnly={readOnly} selected={selection} onToggle={toggle} onOpen={i => setPreview(i.id)} onAction={i => void change([i])} />}
    <footer>
      {progress ? <div role="status">{progress.label}　{progress.done} / {progress.total}
        <progress value={progress.done} max={progress.total} /></div> : !readOnly && !failure && <>
        {chosen.length > 0 && <span>已选 {chosen.length} 项</span>}
        {trash ? <>
          <Button id="trash-restore" disabled={!chosen.length || locked} onClick={() => void change(chosen)}>恢复所选（{chosen.length}）</Button>
          {!!queued.size && <Button type="primary" onClick={() => onSwitch('pending')}>核对待恢复（{queued.size}）</Button>}
        </> : <>
          {!!chosen.length ? <Button onClick={() => void change(chosen)}>撤销所选</Button> :
            <Button type="text" disabled={locked || !items.length || filtered} onClick={() => modal.confirm({
              title: '撤销全部 ' + items.length + ' 项操作？', content: '原文件将保持不变。', okText: '全部撤销', cancelText: '返回',
              onOk: () => change(items),
            })}>撤销全部标记</Button>}
          {filtered || chosen.length ? <Button className="review-apply" onClick={() => {
            setSearch(''); setFolder(''); setCategory(''); resetSelection();
          }}>核对全部 {items.length} 项</Button> :
            <Button id="review-apply" className="review-apply" type="primary" danger={kinds.includes('delete')}
              disabled={locked || !ops.length} onClick={() => only ? void apply() : modal.confirm({
                title: action + '？', content: kinds.map(k => STAGED_KIND_LABEL[k] + ' ' + items.filter(i => i.kind === k).length + ' 项').join('，'),
                okText: '确认执行', okButtonProps: { danger: kinds.includes('delete') }, cancelText: '返回', onOk: apply,
              })}>{action}</Button>}
        </>}
      </>}
    </footer>
    </div>
    {active && <section className="review-preview">
      <header><Button disabled={locked} onClick={() => setPreview('')}>← 返回</Button>
        <strong>{active.name}</strong><small>{current + 1} / {shown.length}</small>
        {!readOnly && <Button disabled={locked || active.queued} onClick={() => void change([active])}>
          {trash ? active.queued ? '待恢复' : '恢复' : '撤销' + STAGED_KIND_LABEL[active.kind]}</Button>}</header>
      <ReviewImage key={active.id} item={active} />
      <footer><Button disabled={locked || !current} onClick={() => navigate(-1)}>上一张</Button>
        <span>{detailsForPreview(active)}</span>
        <Button disabled={locked || current === shown.length - 1} onClick={() => navigate(1)}>下一张</Button></footer>
    </section>}
  </main>;
}
