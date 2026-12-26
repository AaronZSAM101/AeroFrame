import agpl from '../../../LICENSE?raw';
import lgpl from '../../../licenses/rawler-LGPL-2.1.txt?raw';
import { App, Button, Dropdown, Input, Select } from 'antd';
import type { MenuProps } from 'antd';
import { useAppDispatch, useAppSelector } from '../store';
import {
  cycleThemeMode,
  setBaseView,
  setCullFilter,
  setSort,
  setTimeScale,
} from '../store/appSlice';
import type { BaseView, CullFilter, SortKey, ThemeMode, TimeScale } from '../types';
import { workspaceMode, workspaceLabel } from '../utils/workspace';
import { WorkspaceSwitch } from './WorkspaceSwitch';
import { AppBrand } from './AppBrand';

const SORT_OPTIONS = [
  { value: 'date-asc', label: '拍摄日期 ↑ 旧→新' },
  { value: 'date-desc', label: '拍摄日期 ↓ 新→旧' },
  { value: 'name-asc', label: '文件名 A→Z' },
  { value: 'name-desc', label: '文件名 Z→A' },
  { value: 'size-desc', label: '大小 大→小' },
];

const VIEW_OPTIONS = [
  { value: 'flat', label: '全部' },
  { value: 'folder', label: '按文件夹' },
];

const SCALE_OPTIONS = [
  { value: 'none', label: '无' },
  { value: 'year', label: '按年' },
  { value: 'month', label: '按月' },
  { value: 'day', label: '按日' },
];

const CULL_OPTIONS: { value: CullFilter; label: string }[] = [
  { value: 'all', label: '全部' },
  { value: 'unrated', label: '未评分' },
  { value: 'stars1', label: '★1 星以上' },
  { value: 'stars2', label: '★2 星以上' },
  { value: 'stars3', label: '★3 星以上' },
  { value: 'stars4', label: '★4 星以上' },
  { value: 'stars5', label: '★5 星' },
];

const THEME_ICON: Record<ThemeMode, string> = { auto: '◐', light: '☀', dark: '☾' };
const THEME_LABEL: Record<ThemeMode, string> = { auto: '自动', light: '亮色', dark: '暗色' };
const THEME_ORDER: ThemeMode[] = ['auto', 'light', 'dark'];

interface AppHeaderProps {
  stats: string;
  searchValue: string;
  collapseDisabled: boolean;
  collapseAll: boolean;
  onSearchChange: (value: string) => void;
  onReload: () => void;
  onToggleCollapse: () => void;
  onOpenStaged: () => void;
  onOpenTrash: () => void;
  onOpenCompare: () => void;
  onOpenLivery: () => void;
  liveryCount: number;
  onOpenShortcuts: () => void;
  onOpenSetDir: () => void;
  onSortChange: (sort: SortKey) => void;
}

export function AppHeader({
  stats,
  searchValue,
  collapseDisabled,
  collapseAll,
  onSearchChange,
  onReload,
  onToggleCollapse,
  onOpenStaged,
  onOpenTrash,
  onOpenCompare,
  onOpenLivery,
  liveryCount,
  onOpenShortcuts,
  onOpenSetDir,
  onSortChange,
}: AppHeaderProps) {
  const dispatch = useAppDispatch();
  const { modal } = App.useApp();
  const readOnly = useAppSelector((state) => state.app.readOnly);
  const version = useAppSelector((state) => state.app.version);
  const versionSource = useAppSelector((state) => state.app.versionSource);
  const themeMode = useAppSelector((state) => state.app.themeMode);
  const currentSort = useAppSelector((state) => state.app.currentSort);
  const baseView = useAppSelector((state) => state.app.baseView);
  const timeScale = useAppSelector((state) => state.app.timeScale);
  const cullFilter = useAppSelector((state) => state.app.cullFilter);
  const stagedCount = useAppSelector((state) => state.photos.stagedOps.length);

  const repo = 'https://github.com/AaronZSAM101/AeroFrame';
  const revision = version?.match(/-([a-f0-9]{40})$/)?.[1];
  const displayVersion = revision ? version?.slice(0, -41) : version;
  const tag = displayVersion?.match(/^v\d+\.\d+\.\d+[-.a-zA-Z0-9]*$/)?.[0];
  const sourceRef = revision || tag || 'main';
  const nextTheme = THEME_ORDER[(THEME_ORDER.indexOf(themeMode) + 1) % THEME_ORDER.length];
  const themeTitle = `当前：${THEME_LABEL[themeMode]}（点击切到 ${THEME_LABEL[nextTheme]}）`;

  // 低频工具统一收进菜单，目录作为主操作保留。
  const actions: {
    key: string;
    label: string;
    title?: string;
    manageOnly?: boolean;
    run: () => void;
  }[] = [
    {
      key: 'staged',
      label: `📄 待处理${stagedCount ? ` (${stagedCount})` : ''}`,
      manageOnly: true,
      run: onOpenStaged,
    },
    { key: 'trash', label: '♻️ 回收站', manageOnly: true, run: onOpenTrash },
    { key: 'compare', label: '◎ 相似对比', run: onOpenCompare },
    {
      key: 'livery',
      label: `🎨 彩绘提醒${liveryCount ? ` (${liveryCount})` : ''}`,
      title: '查看机场排班中的彩绘和关注机号',
      run: onOpenLivery,
    },
    { key: 'set-dir', label: '⚙️ 目录', title: '切换照片目录', manageOnly: true, run: onOpenSetDir },
    { key: 'shortcuts', label: '⌨ 快捷键', run: onOpenShortcuts },
  ];
  const visibleActions = actions.filter((action) => !action.manageOnly || !readOnly);

  const menuItems: MenuProps['items'] = [
    {
      key: 'collapse',
      label: collapseAll ? '展开全部' : '折叠全部',
      disabled: collapseDisabled,
      onClick: onToggleCollapse,
    },
    { type: 'divider' },
    ...visibleActions.filter((action) => action.key !== 'set-dir').map((action) => ({
      key: action.key,
      label: action.label,
      title: action.title,
      onClick: action.run,
    })),
    { type: 'divider' },
    {
      key: 'about',
      label: '关于 AeroFrame',
      onClick: () => modal.info({
        title: 'AeroFrame 航影',
        okText: '关闭',
        content: <>
          <p title={version || undefined}>{displayVersion || '开发版本'}{versionSource === 'ghcr' ? ' · Docker' : ''}</p>
          <a href={`${repo}/tree/${sourceRef}`} target="_blank" rel="noopener noreferrer">GitHub 源代码</a>
          {tag && <> · <a href={`${repo}/releases/download/${tag}/AeroFrame-Sources.zip`} target="_blank" rel="noopener noreferrer">对应源码包</a></>}
          <details>
            <summary>开源许可 · AGPL-3.0 / LGPL-2.1</summary>
            <p>AeroFrame · AGPL-3.0<br />rawler 0.8.0 · Daniel Vogelbacher, Pedro Côrte-Real and contributors · LGPL-2.1</p>
            <a href={`${repo}/blob/${sourceRef}/THIRD_PARTY_NOTICES.md`} target="_blank" rel="noopener noreferrer">第三方声明与构建说明</a>
            <pre style={{ maxHeight: '32vh', overflow: 'auto', whiteSpace: 'pre-wrap' }}>{agpl + '\n' + lgpl}</pre>
          </details>
        </>,
      }),
    },
  ];

  return (
    <header className="app-header">
      <div className="header-main">
        <div className="brand"><AppBrand /></div>
        <WorkspaceSwitch />
        <Input
          size="small"
          allowClear
          className="toolbar-search"
          placeholder="搜索照片..."
          aria-label="搜索照片"
          value={searchValue}
          onChange={(event) => onSearchChange(event.target.value)}
        />
        <div className="header-actions">
          <Button size="small" onClick={onReload}>↺ 刷新</Button>
          {!readOnly && <Button size="small" title={`设置${workspaceLabel}目录`} onClick={onOpenSetDir}>⚙ 目录</Button>}
          <Button
            size="small"
            onClick={() => dispatch(cycleThemeMode())}
            title={themeTitle}
            aria-label={`主题：${THEME_LABEL[themeMode]}`}
          >
            {THEME_ICON[themeMode]}
          </Button>
          <Dropdown menu={{ items: menuItems }} trigger={['click']} placement="bottomRight">
            <Button size="small" className="toolbar-more">⋯ 更多{(!readOnly && stagedCount > 0) || liveryCount > 0 ? ` (${(readOnly ? 0 : stagedCount) + liveryCount})` : ''}</Button>
          </Dropdown>
        </div>
      </div>
      <div className="header-secondary">
        <div className="toolbar toolbar-filters">
          <label className="toolbar-filter">
            <span className="lbl">显示</span>
            <Select size="small" className="toolbar-select" title="显示" aria-label="显示"
              value={baseView} options={VIEW_OPTIONS}
              onChange={(value: BaseView) => dispatch(setBaseView(value))} />
          </label>
          <label className="toolbar-filter">
            <span className="lbl">时间分组</span>
            <Select size="small" className="toolbar-select" title="时间分组" aria-label="时间分组"
              value={timeScale} options={SCALE_OPTIONS}
              onChange={(value: TimeScale) => dispatch(setTimeScale(value))} />
          </label>
          <label className="toolbar-filter">
            <span className="lbl">排序</span>
            <Select size="small" className="toolbar-select-wide" title="排序" aria-label="排序"
              value={currentSort} options={SORT_OPTIONS}
              onChange={(value: SortKey) => { dispatch(setSort(value)); onSortChange(value); }} />
          </label>
          {workspaceMode === 'culling' && (
          <label className="toolbar-filter">
            <span className="lbl">筛图</span>
            <Select size="small" className="toolbar-select" title="筛图筛选" aria-label="筛图筛选"
              value={cullFilter} options={CULL_OPTIONS}
              onChange={(value: CullFilter) => dispatch(setCullFilter(value))} />
          </label>
          )}
          <Button size="small" className="toolbar-collapse" disabled={collapseDisabled} onClick={onToggleCollapse}>
            {collapseAll ? '展开全部' : '折叠全部'}
          </Button>
        </div>
        <span className="stats" title={stats}>{stats}</span>
      </div>
    </header>
  );
}
