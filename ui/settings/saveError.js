export function saveError(error) {
  const detail = error instanceof Error ? error.message : String(error);
  return `设置保存失败，${detail || "请检查数据目录权限和可用空间后重试"}`;
}
