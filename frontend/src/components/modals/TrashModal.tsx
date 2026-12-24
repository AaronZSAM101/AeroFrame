import { useEffect, useState } from 'react';
import { App as AntdApp, Button, Checkbox, Modal } from 'antd';
import { StageApi } from '../../api/stage';
import { useAppDispatch, useAppSelector } from '../../store';
import { setStagedOps } from '../../store/photosSlice';
import type { TrashItem } from '../../types';
import { errorText } from '../../utils/errors';

interface TrashModalProps {
  open: boolean;
  onClose: () => void;
  onReview: () => void;
}

export function TrashModal({ open, onClose, onReview }: TrashModalProps) {
  const { message } = AntdApp.useApp();
  const dispatch = useAppDispatch();
  const readOnly = useAppSelector((state) => state.app.readOnly);
  const staged = useAppSelector((state) => state.photos.stagedOps);
  const [items, setItems] = useState<TrashItem[]>([]);
  const [selected, setSelected] = useState(new Set<string>());
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState('');

  useEffect(() => {
    if (!open) return;
    let active = true;
    setLoading(true);
    setLoadError('');
    setItems([]);
    setSelected(new Set());
    Promise.all([StageApi.listTrash(), StageApi.list()])
      .then(([trash, ops]) => {
        if (!active) return;
        dispatch(setStagedOps(ops));
        setItems(trash);
      })
      .catch(error => { if (active) setLoadError(errorText(error)); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [open, dispatch]);

  const queued = new Set(staged.filter(op => op.kind === 'restore').map(op => op.src));
  const available = items.filter(item => !queued.has(`.trash/${item.name}`));
  const chosen = available.filter(item => selected.has(item.name));

  const handleRestore = async (targets: TrashItem[]) => {
    if (readOnly || busy || !targets.length) return;
    setBusy(true);
    const completed = new Set<string>();
    let failure = '';
    try {
      for (const item of targets) {
        try {
          await StageApi.stage({
            kind: 'restore',
            src: `.trash/${item.name}`,
            ...(item.original ? { dst: item.original } : {}),
          });
          completed.add(item.name);
        } catch (error) {
          failure ||= errorText(error);
        }
      }
      dispatch(setStagedOps(await StageApi.list()));
      setSelected(previous => new Set([...previous].filter(name => !completed.has(name))));
      if (completed.size) message.success(`${completed.size} 张已加入分批，应用后恢复`);
      if (failure) message.error(`${targets.length - completed.size} 张未加入分批，${failure}`);
    } catch (error) {
      message.error(`无法刷新分批列表，请重新打开回收站核对。 ${errorText(error)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onCancel={onClose}
      closable={!busy}
      keyboard={!busy}
      maskClosable={!busy}
      title="回收站"
      footer={[
        <Button key="close" disabled={busy} onClick={onClose}>关闭</Button>,
        !readOnly && queued.size > 0 && <Button key="review" disabled={busy} onClick={onReview}>查看分批</Button>,
        !readOnly && <Button key="restore" id="trash-restore" type="primary" loading={busy}
          disabled={!chosen.length} onClick={() => void handleRestore(chosen)}>恢复所选（{chosen.length}）</Button>,
      ]}
      destroyOnHidden
    >
      {!readOnly && items.length > 0 && (
        <Checkbox
          id="trash-all"
          style={{ marginBottom: 10 }}
          disabled={busy || !available.length}
          checked={!!available.length && chosen.length === available.length}
          indeterminate={chosen.length > 0 && chosen.length < available.length}
          onChange={event => setSelected(new Set(event.target.checked ? available.map(item => item.name) : []))}
        >全选</Checkbox>
      )}
      <div className="trash-list">
        {!items.length && <p style={{ color: 'var(--muted)' }}>{loading ? '读取中…' : loadError || '回收站为空'}</p>}
        {items.map(item => {
          const pending = queued.has(`.trash/${item.name}`);
          return (
            <div className="trash-item" key={item.name}>
              {!readOnly && <Checkbox
                aria-label={item.original || item.name}
                checked={!pending && selected.has(item.name)}
                disabled={pending || busy}
                onChange={event => {
                  const next = new Set(selected);
                  if (event.target.checked) next.add(item.name);
                  else next.delete(item.name);
                  setSelected(next);
                }}
              />}
              <div className="trash-item-name" title={item.name}>{item.original || item.name}</div>
              {!readOnly && <div className="trash-item-actions">
                {pending ? '待恢复' : <button type="button" disabled={busy} onClick={() => void handleRestore([item])}>恢复</button>}
              </div>}
            </div>
          );
        })}
      </div>
    </Modal>
  );
}
