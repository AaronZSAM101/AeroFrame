import { describe, expect, it } from 'vitest';
import { stripWorkspace, workspaceForPath, workspacePath } from './workspace';

describe('workspace routes', () => {
  it('keeps culling and finished paths separate while accepting legacy links', () => {
    expect(workspaceForPath('/culling/cull/Burst/a.CR3')).toBe('culling');
    expect(workspaceForPath('/culling-other')).toBe('finished');
    expect(workspaceForPath('/finished/view/a.jpg')).toBe('finished');
    expect(stripWorkspace('/finished/view/a.jpg')).toBe('/view/a.jpg');
    expect(stripWorkspace('/culling/cull/a.CR3')).toBe('/cull/a.CR3');
    expect(stripWorkspace('/view/a.jpg')).toBe('/view/a.jpg');
    expect(stripWorkspace('/culling')).toBe('/');
  });
  it('encodes the selected workspace in gallery and viewer URLs', () => {
    expect(workspacePath('/', 'finished')).toBe('/finished/');
    expect(workspacePath('/cull/Burst/a.CR3', 'culling')).toBe('/culling/cull/Burst/a.CR3');
  });
});
