import { useState } from 'react';
import { App, Segmented } from 'antd';
import { CullingApi } from '../api/culling';
import { PhotosApi } from '../api/photos';
import { switchWorkspace, workspaceMode, type WorkspaceMode } from '../utils/workspace';

export function WorkspaceSwitch() {
  const [busy, setBusy] = useState(false);
  const { message } = App.useApp();
  const change = async (mode: WorkspaceMode) => {
    if (busy || mode === workspaceMode) return;
    setBusy(true);
    try {
      await CullingApi.flush();
      try { await PhotosApi.rememberWorkspace(mode); }
      catch { /* Switching remains available when application settings are read-only. */ }
      switchWorkspace(mode);
    } catch {
      message.error('筛图标记尚未保存，请重试后切换模式');
      setBusy(false);
    }
  };
  return (
    <Segmented
      className="workspace-switch"
      aria-label="工作模式"
      size="small"
      value={workspaceMode}
      disabled={busy}
      options={[{ label: '筛图模式', value: 'culling' }, { label: '成片模式', value: 'finished' }]}
      onChange={(mode) => void change(mode as WorkspaceMode)}
    />
  );
}
