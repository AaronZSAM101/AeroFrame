interface EmptyStateProps {
  visible: boolean;
  error?: string | null;
  searching?: boolean;
  onRetry?: () => void;
}

export function EmptyState({ visible, error, searching, onRetry }: EmptyStateProps) {
  return (
    <div id="empty" style={{ display: visible ? 'flex' : 'none' }}>
      <svg width="52" height="52" fill="none" stroke="currentColor" strokeWidth="1.2" viewBox="0 0 24 24">
        <rect x="3" y="3" width="18" height="18" rx="2" />
        <circle cx="8.5" cy="8.5" r="1.5" />
        <path d="M21 15l-5-5L5 21" />
      </svg>
      <h2>{error ? '照片加载失败' : searching ? '没有匹配的照片' : '图库为空'}</h2>
      <p>{error || (searching ? '试试其他关键词或清除搜索。' : '请检查照片目录是否已挂载，以及目录内是否有支持的照片。')}</p>
      {error && <button type="button" onClick={onRetry}>重试</button>}
    </div>
  );
}
