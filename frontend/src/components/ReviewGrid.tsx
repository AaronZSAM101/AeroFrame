import { useLayoutEffect, useRef, useState } from 'react';
import { Checkbox } from 'antd';
import type { Photo, StagedOp } from '../types';
import { columnCount, padPx, windowSlice } from '../utils/rowWindow';
import { useFullSizeSource } from '../hooks/useFullSizeSource';
import { useDeferredPan, usePhotoPan } from '../hooks/usePhotoPan';
import { imagePixels } from '../utils/viewer';
import { encodePath, previewUrl, thumbUrl } from '../utils/paths';
import { workspacePrefix } from '../utils/workspace';
import { STAGED_KIND_LABEL } from '../utils/staged';
import { FIELDS } from './modals/ExifEditModal';

export interface ReviewItem extends StagedOp {
  name: string;
  folder: string;
  photo?: Photo;
  queued?: boolean;
  conflict?: boolean;
}

function imageUrl(item: ReviewItem, size: 'thumb' | 'preview') {
  if (item.kind === 'restore') {
    const ext = item.name.match(/\.([a-z0-9]{1,8})$/i)?.[1] ?? '';
    return workspacePrefix + '/api/trash/image/' + encodeURIComponent(item.src.slice(7)) +
      '?ext=' + ext + '&side=' + (size === 'thumb' ? 400 : 2400);
  }
  if (!item.photo) return workspacePrefix + (size === 'thumb' ? '/thumb/' : '/preview/') + encodePath(item.src);
  if (size === 'thumb') return thumbUrl(item.photo);
  return previewUrl(item.photo);
}

export function details(item: ReviewItem) {
  if (item.kind === 'exif' && item.exif) {
    const fields = [{ key: 'date_taken' as const, label: '拍摄日期' }, ...FIELDS];
    return fields.flatMap(({ key, label }) => {
      const before = item.photo?.exif?.[key] ?? '—';
      const after = item.exif?.[key] ?? '—';
      return before === after ? [] : [label + ' ' + before + ' → ' + after];
    }).join('　');
  }
  if (item.kind === 'restore') return item.dst ? item.folder || '根目录' : '原路径未知';
  return item.dst ? item.src + ' → ' + item.dst : item.folder || '根目录';
}

interface GridProps {
  items: ReviewItem[];
  width: number;
  trash: boolean;
  locked: boolean;
  readOnly: boolean;
  selected: Set<string>;
  onToggle: (index: number, shift: boolean) => void;
  onOpen: (item: ReviewItem) => void;
  onAction: (item: ReviewItem) => void;
}

export function ReviewGrid({ items, width, trash, locked, readOnly, selected, onToggle, onOpen, onAction }: GridProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ width: 800, height: 600, top: 0 });
  useLayoutEffect(() => {
    const el = ref.current!;
    const measure = () => setBox({ width: el.clientWidth, height: el.clientHeight, top: el.scrollTop });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    el.addEventListener('scroll', measure);
    return () => { el.removeEventListener('scroll', measure); observer.disconnect(); };
  }, []);
  const gap = width ? 16 : 0;
  const columns = width ? columnCount(box.width, width, gap) : 1;
  const rowHeight = width ? Math.round((box.width + gap - columns * gap) / columns * 2 / 3) + 64 : 84;
  const size = { gap, rowHeight, columns };
  const slice = windowSlice({ items: items.length, size, bandTop: box.top, bandHeight: box.height });
  const pad = padPx(slice, size);
  return (
    <div ref={ref} className={'review-scroll ' + (width ? 'tiles' : 'rows')}>
      <div className="review-grid" style={{ paddingTop: pad.top, paddingBottom: pad.bottom, gap,
        gridTemplateColumns: 'repeat(' + columns + ', minmax(0,1fr))', gridAutoRows: rowHeight }}>
        {items.slice(slice.start, slice.end).map((item, offset) => {
          const checked = selected.has(item.id);
          const description = details(item);
          return (
            <article key={item.id} className={(trash ? 'trash-item' : 'staged-item') + (checked ? ' picked' : '') +
              (item.conflict ? ' conflict' : '')} data-kind={item.kind}>
              {!readOnly && <Checkbox aria-label={item.name} checked={checked} disabled={locked || item.queued}
                onChange={e => onToggle(slice.start + offset, (e.nativeEvent as MouseEvent).shiftKey)} />}
              <button className="review-shot" type="button" disabled={locked} aria-label={'预览 ' + item.name}
                onClick={event => event.shiftKey || event.metaKey || event.ctrlKey
                  ? onToggle(slice.start + offset, event.shiftKey) : onOpen(item)}>
                <img alt="" src={imageUrl(item, 'thumb')} onError={e => { e.currentTarget.hidden = true; }} onLoad={e => { e.currentTarget.hidden = false; }} />
                {!trash && <span>{item.conflict ? '目标重名' : item.replace ? '覆盖' : STAGED_KIND_LABEL[item.kind]}</span>}
              </button>
              <div className="review-caption">
                <strong title={item.name}>{item.name}</strong>
                <small title={description}>{description}</small>
              </div>
              {item.queued ? <span className="review-queued">待恢复</span> : !readOnly &&
                <button className="review-action" type="button" disabled={locked}
                  onClick={() => onAction(item)}>{trash ? '恢复' : '撤销'}</button>}
            </article>
          );
        })}
      </div>
    </div>
  );
}

export function ReviewImage({ item }: { item: ReviewItem }) {
  const [actual, setActual] = useState(false);
  const [error, setError] = useState(false);
  const point = useRef({ x: 0.5, y: 0.5 });
  const full = useFullSizeSource(item.photo || null, undefined, 2400, actual);
  const deferred = useDeferredPan();
  const pan = usePhotoPan(item.id, focus => {
    point.current = focus;
    setActual(!actual);
  }, deferred);
  const ref = useRef<HTMLImageElement>(null);
  function measure() {
    const img = ref.current;
    if (!img || !img.naturalWidth) return;
    const box = img.parentElement!;
    if (actual) {
      const { width } = imagePixels(img.naturalWidth, img.naturalHeight,
        img.src.includes('/preview/') ? item.photo?.exif : undefined);
      if (item.photo && img.src.includes('/preview/') && width === img.naturalWidth) {
        deferred.current ??= { key: item.id, x: 0, y: 0 };
        img.style.width = Math.min(box.clientWidth, box.clientHeight * width / img.naturalHeight) + 'px';
        return;
      }
      img.style.width = width / (window.devicePixelRatio || 1) + 'px';
      box.scrollTo(img.width * point.current.x - box.clientWidth / 2 + (deferred.current?.x ?? 0),
        img.height * point.current.y - box.clientHeight / 2 + (deferred.current?.y ?? 0));
    } else img.style.width = '';
    deferred.current = null;
  }
  useLayoutEffect(measure, [actual, item.photo?.exif.image_width, item.photo?.exif.image_height]);
  return <div className="review-image" {...pan} onScroll={e => {
    const box = e.currentTarget;
    const img = ref.current;
    if (actual && !deferred.current && img?.width && img.height) point.current = {
      x: box.scrollWidth > box.clientWidth ? (box.scrollLeft + box.clientWidth / 2) / img.width : point.current.x,
      y: box.scrollHeight > box.clientHeight ? (box.scrollTop + box.clientHeight / 2) / img.height : point.current.y,
    };
  }}>
    {error ? <button onClick={() => { setError(false); setActual(false); }}>无法加载，重试预览</button> :
      <img ref={ref} data-zoom-image draggable={false} className={actual ? 'actual' : ''} alt={item.name}
        src={full.src || imageUrl(item, 'preview')} onError={() => setError(true)}
        onLoad={e => { full.previewLoaded(e.currentTarget); measure(); }} />}
  </div>;
}
