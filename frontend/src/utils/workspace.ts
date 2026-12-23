export type WorkspaceMode = 'finished' | 'culling';

export function workspaceForPath(pathname: string): WorkspaceMode {
  return pathname === '/culling' || pathname.startsWith('/culling/') ? 'culling' : 'finished';
}

export const workspaceMode: WorkspaceMode = typeof window === 'undefined'
  ? 'finished' : workspaceForPath(window.location.pathname);
export const workspacePrefix = workspaceMode === 'culling' ? '/culling'
  : typeof window !== 'undefined' && (window.location.pathname === '/finished' || window.location.pathname.startsWith('/finished/')) ? '/finished' : '';
export const workspaceLabel = workspaceMode === 'culling' ? '筛图' : '成片';

export function workspacePath(path: string, mode: WorkspaceMode = workspaceMode): string {
  return `/${mode}${path}`;
}

export function stripWorkspace(pathname: string): string {
  for (const prefix of ['/culling', '/finished']) {
    if (pathname === prefix || pathname.startsWith(`${prefix}/`)) return pathname.slice(prefix.length) || '/';
  }
  return pathname;
}

export function rememberWorkspaceLocation(): void {
  try {
    localStorage.setItem(`aeroframe:location:${workspaceMode}`, `${location.pathname}${location.search}${location.hash}`);
  } catch { /* Browser storage is optional. */ }
}

export function switchWorkspace(mode: WorkspaceMode): void {
  if (mode === workspaceMode) return;
  rememberWorkspaceLocation();
  let target = workspacePath('/', mode);
  try {
    const saved = localStorage.getItem(`aeroframe:location:${mode}`);
    if (saved && saved.startsWith('/') && !saved.startsWith('//') && workspaceForPath(saved.split('?')[0].split('#')[0]) === mode) target = saved;
  } catch { /* Start at the workspace root when storage is unavailable. */ }
  window.location.assign(target);
}
