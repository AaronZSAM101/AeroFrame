// Use the full display order, including rows outside the virtual viewport.
export function extendSelection(order: string[], selected: Iterable<string>, anchor: string | null, id: string) {
  const start = anchor ? order.indexOf(anchor) : -1;
  const end = order.indexOf(id);
  const next = new Set(selected);
  if (start < 0 || end < 0) next.add(id);
  else for (const key of order.slice(Math.min(start, end), Math.max(start, end) + 1)) next.add(key);
  return { selected: next, anchor: start < 0 ? id : order[start] };
}

export function selectionKey(event: KeyboardEvent, hasSelection: boolean) {
  if (event.defaultPrevented || event.isComposing || event.altKey ||
      (event.target instanceof Element && event.target.closest(
        'input:not([type=checkbox]):not([type=range]),textarea,select,[contenteditable]:not([contenteditable=false]),.ant-select,[role=dialog],[role=textbox]'
      ))) return;
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'a') {
    event.preventDefault();
    return event.shiftKey ? 'clear' : 'all';
  }
  if (event.key === 'Escape' && hasSelection) {
    event.preventDefault();
    return 'clear';
  }
}
