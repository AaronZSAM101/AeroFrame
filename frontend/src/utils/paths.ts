import { stripWorkspace, workspacePrefix } from './workspace';
import type { Photo } from '../types';

export function subpath(p: Pick<Photo, 'folder' | 'filename'>): string {
  return p.folder ? `${p.folder}/${p.filename}` : p.filename;
}

export function encodePath(p: string): string {
  return p.split('/').map(encodeURIComponent).join('/');
}

function decodePagePath(pathname: string, prefix: string): string | null {
  pathname = stripWorkspace(pathname);
  if (!pathname.startsWith(prefix)) return null;
  try {
    return decodeURIComponent(pathname.slice(prefix.length));
  } catch {
    return pathname.slice(prefix.length);
  }
}

export function decodeViewerPath(pathname: string): string | null {
  return decodePagePath(pathname, '/view/');
}

export function decodeCullPath(pathname: string): string | null {
  return decodePagePath(pathname, '/cull/');
}

export function photoVersion(p: Pick<Photo, 'mtime' | 'size'>): string {
  const mtime = Number.isFinite(p?.mtime) ? p.mtime : 0;
  const size = Number.isFinite(p?.size) ? p.size : 0;
  return `${mtime}-${size}`;
}

export function thumbUrl(p: Photo): string {
  return `${workspacePrefix}/thumb/${encodePath(subpath(p))}?v=${photoVersion(p)}`;
}

export function previewUrl(p: Photo): string {
  return `${workspacePrefix}/preview/${encodePath(subpath(p))}?v=${photoVersion(p)}`;
}

export function photoUrl(p: Photo): string {
  return `${workspacePrefix}/photos/${encodePath(subpath(p))}?v=${photoVersion(p)}`;
}

export function splitSubpath(sp: string): { folder: string; name: string } {
  const i = sp.lastIndexOf('/');
  return i >= 0
    ? { folder: sp.slice(0, i), name: sp.slice(i + 1) }
    : { folder: '', name: sp };
}

export function joinSubpath(folder: string, name: string): string {
  return folder ? `${folder}/${name}` : name;
}

const RAW_EXTENSIONS = new Set(['3fr', 'arw', 'cr2', 'cr3', 'dng', 'iiq', 'kdc', 'mrw', 'nef', 'nrw', 'orf', 'pef', 'raf', 'raw', 'rw2', 'sr2', 'srf', 'x3f']);

export function fullSizeUrl(photo: Photo): string {
  return `${workspacePrefix}/full/${encodePath(subpath(photo))}?v=${photoVersion(photo)}`;
}

export function isRawPhoto(photo: Photo): boolean {
  const extension = photo.filename.split('.').pop()?.toLowerCase() ?? '';
  return RAW_EXTENSIONS.has(extension);
}

export function viewerUrl(photo: Photo, side?: number): string {
  if (!isRawPhoto(photo)) return photoUrl(photo);
  return previewUrl(photo) + (side ? `&side=${side}` : '');
}
