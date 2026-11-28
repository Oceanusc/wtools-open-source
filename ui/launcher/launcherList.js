export const LIST_ROW_HEIGHT = 52;
export const LIST_ROW_GAP = 2;
export const LIST_ROW_STRIDE = LIST_ROW_HEIGHT + LIST_ROW_GAP;

const WINDOW_ROWS = 24;
const ROWS_BEFORE_VIEWPORT = 6;

export function visibleListRange(count, scrollTop) {
  const firstVisibleRow = Math.floor(scrollTop / LIST_ROW_STRIDE);
  const lastStart = Math.max(0, count - WINDOW_ROWS);
  const start = Math.min(lastStart, Math.max(0, firstVisibleRow - ROWS_BEFORE_VIEWPORT));
  return { start, end: Math.min(count, start + WINDOW_ROWS) };
}
