import { computed } from "vue";

export function useLauncherResults({ rows, icons, view, query, context }) {
  const hasSearchContent = computed(() => Boolean(query.value.trim() || context.value));
  const commands = computed(() => rows.value.map((row, index) => ({
    ...row, index, id: "result-" + index,
    name: row.title, path: row.detail, type: row.kind === "plugin" ? "plugin" : "direct",
    pluginExplain: row.kind === "plugin" ? row.title : undefined,
    pluginName: row.kind === "plugin" ? row.detail : undefined,
    isPinnedInSearch: row.recommendationPinned,
    iconSources: icons.value[index],
  })));
  const windowMatchedActions = computed(() => commands.value.filter((app) => app.windowMatch));
  const recommendations = computed(() => commands.value.filter((app) => app.recommendation));
  const regularCommands = computed(() => commands.value.filter((app) => !app.windowMatch && !app.recommendation));
  const listCommands = computed(() => {
    if (view.value === "history") return commands.value;
    if (!hasSearchContent.value) return windowMatchedActions.value;
    return [...regularCommands.value, ...recommendations.value, ...windowMatchedActions.value];
  });
  const recentApps = computed(() => regularCommands.value
    .filter((app) => app.recentOrder != null)
    .sort((a, b) => a.recentOrder - b.recentOrder));
  const displayApps = computed(() => (recentApps.value.length ? recentApps.value
    : regularCommands.value.filter((app) => app.pinnable && !app.pinned))
    .map((app) => ({ ...app, id: "recent-" + app.index })));
  const pinnedApps = computed(() => regularCommands.value
    .filter((app) => app.pinOrder != null)
    .sort((a, b) => a.pinOrder - b.pinOrder)
    .map((app) => ({ ...app, id: "pinned-" + app.index })));
  const bestSearchResults = computed(() => hasSearchContent.value && !context.value && !query.value.trimStart().startsWith("=")
    ? regularCommands.value : []);
  const bestMatches = computed(() => hasSearchContent.value && !bestSearchResults.value.length ? regularCommands.value : []);

  return {
    hasSearchContent,
    windowMatchedActions,
    recommendations,
    listCommands,
    recentApps,
    displayApps,
    pinnedApps,
    bestSearchResults,
    bestMatches,
  };
}
