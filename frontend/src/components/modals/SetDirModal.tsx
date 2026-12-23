import { useEffect, useState } from 'react';
import { Button, Input, Modal } from 'antd';
import { CullingApi } from '../../api/culling';
import { PhotosApi } from '../../api/photos';
import { workspaceLabel } from '../../utils/workspace';
import { StageApi } from '../../api/stage';
import { errorText } from '../../utils/errors';

interface SetDirModalProps {
  open: boolean;
  onClose: () => void;
  onChanged: () => Promise<void> | void;
}

export function SetDirModal({ open, onClose, onChanged }: SetDirModalProps) {
  const [nativePicker, setNativePicker] = useState(false);
  const [path, setPath] = useState('');
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setMessage('');
    let active = true;
    PhotosApi.getConfig().then((config) => { if (active) setPath(config.needsLibrary ? '' : config.photosDir ?? ''); }).catch(() => {});
    StageApi.allowSetDir().then((config) => { if (active) setNativePicker(!!config.nativePicker); }).catch(() => { if (active) setNativePicker(false); });
    return () => { active = false; };
  }, [open]);

  const browse = async () => {
    setBusy(true);
    setMessage('');
    try {
      const result = await StageApi.pickFolder();
      if (result.path) setPath(result.path);
    } catch (error) { setMessage(`选择目录失败，可手动输入路径：${errorText(error)}`); }
    finally { setBusy(false); }
  };

  const commit = async () => {
    if (busy) return;
    const value = path.trim();
    setMessage('');
    if (!value) {
      setMessage('请输入目录路径');
      return;
    }
    setBusy(true);
    try {
      await CullingApi.flush();
      await StageApi.setPhotosDir(value);
      setMessage('切换成功，正在刷新照片…');
      await onChanged();
      onClose();
    } catch (error) {
      setMessage(`切换失败: ${errorText(error)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onCancel={busy ? undefined : onClose}
      closable={!busy}
      maskClosable={!busy}
      keyboard={!busy}
      title={`设置${workspaceLabel}目录`}
      width={520}
      footer={[
        <Button key="cancel" disabled={busy} onClick={onClose}>取消</Button>,
        <Button key="ok" type="primary" loading={busy} onClick={commit}>保存目录</Button>,
      ]}
      destroyOnHidden
    >
      <label className="modal-field-label">目录路径（绝对路径）</label>
      {nativePicker && <Button disabled={busy} onClick={() => void browse()} style={{ marginBottom: 12 }}>浏览文件夹…</Button>}
      <Input
        disabled={busy}
        value={path}
        placeholder="/path/to/photos"
        onChange={(event) => setPath(event.target.value)}
        onPressEnter={commit}
      />
      {message && <div style={{ marginTop: 8, color: 'var(--muted)' }}>{message}</div>}
    </Modal>
  );
}
