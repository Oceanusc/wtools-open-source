<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { localSearchHost, type FileAction, type FileCategory, type FileMatch, type FileOrder, type FilePage, type FilePreview } from "../host/localSearch";
import searchIcon from "../assets/local-search.png";
import MenuActionIcon from "./MenuActionIcon.vue";
import IndexProgress from "./IndexProgress.vue";
import { addPage, createEngineWait, withPageTimeout, type CachedPage } from "../local-search/resultPages";
import { createPreviewQueue } from "../local-search/previewQueue";

const categories: [FileCategory, string][] = [
  ["all", "全部"], ["folders", "文件夹"], ["files", "文件"],
  ["excel", "Excel"], ["word", "Word"], ["presentation", "PowerPoint"], ["pdf", "PDF"],
  ["image", "图片"], ["video", "视频"], ["audio", "音频"], ["archive", "压缩文件"], ["dll", "DLL"],
];
const orders: [FileOrder, string][] = [
  ["modifiedNewest", "修改时间 · 最新"], ["modifiedOldest", "修改时间 · 最早"],
  ["nameAscending", "名称 · 升序"], ["nameDescending", "名称 · 降序"],
  ["sizeLargest", "大小 · 从大到小"], ["sizeSmallest", "大小 · 从小到大"],
];
const rowHeight = 52;
const overscan = 6;
const preload = 12;
const requestTimeoutMs = 120_000;
const driveWaitMs = 120_000;
const pollDelayMs = { starting: 300, indexing: 2000, unresponsive: 5000, indexed: 0, queryTimeout: 2000 };
const query = ref("");
const drive = ref("");
const drives = ref<string[]>([]);
const category = ref<FileCategory>("all");
const order = ref<FileOrder>("modifiedNewest");
const rows = shallowRef<FileMatch[]>([]);
const rowOffset = ref(0);
let pages: CachedPage[] = [];
const hasPrevious = ref(false);
let retryDirection = 1;
const total = ref(0);
const canIndexDrive = ref(false);
const suggestNtfs = ref(false);
const indexPhase = ref<Exclude<FilePage["status"], "ready"> | "drive" | null>(null);
const hasMore = ref(false);
const selected = shallowRef<FileMatch | null>(null);
const input = ref<HTMLInputElement | null>(null);
const list = ref<HTMLDivElement | null>(null);
const scrollTop = ref(0);
const viewportHeight = ref(0);
const busy = ref(false);
const loadingMore = ref(false);
const loadError = ref("");
const updatingIndex = ref(false);
const progress = computed(() => updatingIndex.value ? "setup" : indexPhase.value);
const openingIndexSettings = ref(false);
const notice = ref("");
const waitingForDrive = ref("");
const showPreview = ref(false);
const preview = ref<FilePreview | { kind: "error"; message: string } | null>(null);
const previewBusy = ref(false);
const menu = ref<{ x: number; y: number } | null>(null);
const firstVisible = computed(() => Math.floor(scrollTop.value / rowHeight));
const renderStart = computed(() => Math.min(rows.value.length, Math.max(0, firstVisible.value - overscan)));
const renderEnd = computed(() => Math.min(
  rows.value.length, Math.ceil((scrollTop.value + viewportHeight.value) / rowHeight) + overscan,
));
const visibleRows = computed(() => rows.value.slice(renderStart.value, renderEnd.value));
const pageDirection = computed(() => {
  if (busy.value || loadingMore.value || updatingIndex.value || loadError.value) return 0;
  if (hasPrevious.value && renderStart.value <= preload) return -1;
  if (hasMore.value && rows.value.length - renderEnd.value <= preload) return 1;
  return 0;
});
const number = new Intl.NumberFormat("zh-CN");
const decimal = new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 1 });
const date = new Intl.DateTimeFormat("zh-CN", { dateStyle: "short", timeStyle: "medium" });
let request = 0;
let queryTimeouts = 0;
let engineTimedOut = createEngineWait();
const previews = createPreviewQueue(localSearchHost.preview);
let timer: ReturnType<typeof setTimeout> | undefined;
let requestTimer: ReturnType<typeof setTimeout> | undefined;
let listObserver: ResizeObserver | undefined;
let refreshAfterSettings = false;
let searchAfterIndex = false;
let unmounted = false;

function queryPage(page: number, indexOnly = false) {
  return localSearchHost.query({
    query: query.value, drive: drive.value || null, category: category.value, order: order.value, page, indexOnly,
  });
}

function cachePage(index: number, next: FilePage) {
  const result = addPage(pages, index, next);
  pages = result.pages;
  rows.value = result.rows;
  rowOffset.value = result.offset;
  total.value = next.total;
  hasPrevious.value = pages[0].index > 0;
  hasMore.value = (pages[pages.length - 1].index + 1) * next.pageSize < next.total;
}

async function loadMore(direction: number) {
  if (!pages.length || busy.value || loadingMore.value || updatingIndex.value) return;
  if (direction < 0 ? !hasPrevious.value : !hasMore.value) return;
  const token = request;
  const page = direction < 0 ? pages[0].index - 1 : pages[pages.length - 1].index + 1;
  loadingMore.value = true;
  loadError.value = "";
  try {
    const next = await withPageTimeout(queryPage(page), 15_000);
    if (token !== request) return;
    if (next.status !== "ready" || page * next.pageSize >= next.total) {
      search();
      return;
    }
    // The user may have reversed direction during the request. Never evict
    // their current viewport to install an obsolete prefetch.
    if (direction < 0 ? renderStart.value > preload : rows.value.length - renderEnd.value > preload) return;
    const oldIndex = firstVisible.value;
    const anchor = rows.value[oldIndex]?.path;
    cachePage(page, next);
    const newIndex = rows.value.findIndex(row => row.path === anchor);
    if (newIndex >= 0 && newIndex !== oldIndex) {
      scrollTop.value = Math.max(0, scrollTop.value + (newIndex - oldIndex) * rowHeight);
      await nextTick();
      if (token !== request) return;
      if (list.value) list.value.scrollTop = scrollTop.value;
    }
    selected.value = rows.value.find(row => row.path === selected.value?.path)
      ?? rows.value[firstVisible.value] ?? rows.value[0] ?? null;
  } catch (error) {
    if (token === request) {
      retryDirection = direction;
      loadError.value = String(error);
    }
  } finally {
    if (token === request) loadingMore.value = false;
  }
}

watch(pageDirection, (direction) => {
  if (direction) void loadMore(direction);
});

function clearSearchTimers() {
  clearTimeout(timer);
  clearTimeout(requestTimer);
}

function stopWaiting(message: string) {
  clearSearchTimers();
  request++;
  busy.value = false;
  indexPhase.value = null;
  waitingForDrive.value = "";
  notice.value = message;
}

function resetResults() {
  busy.value = true;
  loadingMore.value = false;
  loadError.value = "";
  rows.value = [];
  pages = [];
  rowOffset.value = 0;
  total.value = 0;
  canIndexDrive.value = false;
  suggestNtfs.value = false;
  if (indexPhase.value === "drive" || indexPhase.value === "queryTimeout") indexPhase.value = null;
  queryTimeouts = 0;
  hasMore.value = false;
  hasPrevious.value = false;
  engineTimedOut = createEngineWait();
  selected.value = null;
  list.value?.scrollTo(0, 0);
  scrollTop.value = 0;
  menu.value = null;
  notice.value = "";
}

function search(indexNotice = "", delay = 0) {
  if (unmounted) return;
  if (updatingIndex.value) {
    searchAfterIndex = true;
    return;
  }
  clearSearchTimers();
  const token = ++request;
  const previous = selected.value?.path;
  resetResults();
  notice.value = indexNotice;
  if (delay) timer = setTimeout(() => fetchFirstPage(token, previous, indexNotice), delay);
  else void fetchFirstPage(token, previous, indexNotice);
}

async function fetchFirstPage(token: number, previous: string | undefined, indexNotice: string, driveDeadline?: number) {
  // Bound each host call, not the total duration of a responsive index build.
  requestTimer = setTimeout(() => stopWaiting("搜索请求未返回，请点击「搜索」重试。"), requestTimeoutMs);
  try {
    const phase = indexPhase.value;
    const next = await queryPage(0, phase === "starting" || phase === "indexing" || phase === "unresponsive");
    if (token !== request) return;
    clearTimeout(requestTimer);
    if (engineTimedOut(next.status, performance.now())) {
      stopWaiting("Everything 已连续 90 秒无响应。请检查引擎状态后重新搜索。");
      return;
    }
    if (next.status !== "ready") {
      if (driveDeadline !== undefined && performance.now() >= driveDeadline) {
        stopWaiting(`等待 ${drive.value}: 盘的查询结果超时，请稍后重新搜索。`);
        return;
      }
      if (next.status === "queryTimeout" && ++queryTimeouts > 2) {
        stopWaiting("Everything 查询多次超时。请稍后重试或缩小搜索范围。");
        return;
      }
      indexPhase.value = next.status;
      timer = setTimeout(() => fetchFirstPage(token, previous, indexNotice, driveDeadline), pollDelayMs[next.status]);
      return;
    }
    queryTimeouts = 0;
    if (next.driveEmpty && drive.value === waitingForDrive.value) {
      // Keep the first empty result's deadline across engine state changes and retries.
      const deadline = driveDeadline ?? performance.now() + driveWaitMs;
      if (performance.now() < deadline) {
        indexPhase.value = "drive";
        timer = setTimeout(() => fetchFirstPage(token, previous, indexNotice, deadline), 2000);
        return;
      }
      indexNotice = `索引已加载，${drive.value}: 盘仍无结果。请在「索引设置」中检查范围。`;
    }
    canIndexDrive.value = next.canIndexDrive;
    suggestNtfs.value = next.suggestNtfs;
    indexPhase.value = null;
    if (waitingForDrive.value === drive.value) waitingForDrive.value = "";
    cachePage(0, next);
    selected.value = rows.value.find((row) => row.path === previous) || rows.value[0] || null;
    notice.value = indexNotice || (next.driveEmpty ? `索引中暂无 ${drive.value}: 盘的文件，可在「索引设置」中检查范围。` : "");
  } catch (error) {
    if (token !== request) return;
    stopWaiting(String(error));
  } finally {
    if (token === request) busy.value = false;
  }
}

watch([query, drive, category, order], () => {
  // Invalidate stale actions now and debounce only the host request.
  search("", 160);
});

async function loadDrives() {
  try {
    drives.value = await localSearchHost.drives();
    if (drive.value && !drives.value.includes(drive.value)) drive.value = "";
  } catch (error) {
    console.error("无法读取磁盘列表", error);
  }
}

function refreshPreview() {
  const path = selected.value?.path;
  previews.cancel();
  preview.value = null;
  previewBusy.value = false;
  if (!showPreview.value || !path || selected.value?.directory) return;
  previewBusy.value = true;
  previews.schedule(path, (next) => {
    preview.value = next;
    previewBusy.value = false;
  }, (error) => {
    preview.value = { kind: "error", message: String(error) };
    previewBusy.value = false;
  });
}

watch([showPreview, () => selected.value?.path], refreshPreview);

function onListScroll() {
  const scroller = list.value;
  if (!scroller) return;
  scrollTop.value = scroller.scrollTop;
  menu.value = null;
  const focusedRow = document.activeElement?.closest<HTMLTableRowElement>(".result-row");
  if (!focusedRow || !scroller.contains(focusedRow)) return;
  const index = Number(focusedRow.dataset.index);
  if (index < renderStart.value || index >= renderEnd.value) scroller.focus({ preventScroll: true });
}

function handleKeys(event: KeyboardEvent) {
  if (event.isComposing || event.keyCode === 229 || event.defaultPrevented) return;
  if (event.ctrlKey && event.key.toLowerCase() === "l") {
    event.preventDefault();
    input.value?.select();
    return;
  }
  if (event.target === input.value) {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      void moveSelection(rows.value.findIndex(row => row.path === selected.value?.path));
    }
    return;
  }
  if (!list.value?.contains(event.target as Node)) return;
  const index = rows.value.findIndex(row => row.path === selected.value?.path);
  const step = Math.max(1, Math.floor(viewportHeight.value / rowHeight) - 1);
  switch (event.key) {
    case "Home": void moveSelection(0); break;
    case "End": void moveSelection(rows.value.length - 1); break;
    case "PageUp": void moveSelection(index - step); break;
    case "PageDown": void moveSelection(index + step); break;
    case "Enter": if (!event.repeat) void fileAction(event.ctrlKey ? "locate" : "open"); break;
    case "Escape": input.value?.focus(); break;
    default: return;
  }
  event.preventDefault();
}

async function moveSelection(index: number) {
  const scroller = list.value;
  index = Math.max(0, Math.min(index, rows.value.length - 1));
  const row = rows.value[index];
  if (!row || !scroller) return;
  selected.value = row;
  const bodyHeight = scroller.clientHeight - (scroller.querySelector("thead")?.offsetHeight || 0);
  const top = index * rowHeight;
  if (top < scroller.scrollTop) scroller.scrollTop = top;
  else if (top + rowHeight > scroller.scrollTop + bodyHeight) scroller.scrollTop = top + rowHeight - bodyHeight;
  scrollTop.value = scroller.scrollTop;
  await nextTick();
  if (selected.value === row) scroller.querySelector<HTMLTableRowElement>(`tr[data-index="${index}"]`)?.focus({ preventScroll: true });
}

function openMenu(event: MouseEvent, row: FileMatch) {
  selected.value = row;
  menu.value = {
    x: Math.max(0, Math.min(event.clientX, window.innerWidth - 166)),
    y: Math.max(0, Math.min(event.clientY, window.innerHeight - 82)),
  };
}

async function fileAction(action: FileAction, row = selected.value) {
  menu.value = null;
  if (!row || busy.value || !rows.value.some(item => item.path === row.path)) return;
  try {
    await localSearchHost.action(row.path, action);
  } catch (error) {
    notice.value = String(error);
  }
}

async function indexSettings() {
  if (openingIndexSettings.value) return;
  openingIndexSettings.value = true;
  try {
    refreshAfterSettings = true;
    await localSearchHost.openIndexSettings();
  } catch (error) {
    refreshAfterSettings = false;
    notice.value = String(error);
  } finally {
    openingIndexSettings.value = false;
  }
}

async function indexSelectedDrive() {
  const letter = drive.value;
  if (!letter || updatingIndex.value) return;
  clearSearchTimers();
  request++;
  searchAfterIndex = busy.value;
  busy.value = false;
  loadingMore.value = false;
  updatingIndex.value = true;
  notice.value = "";
  let added;
  let indexNotice = "";
  try {
    added = await localSearchHost.indexDrive(letter);
  } catch (error) {
    indexNotice = String(error);
  } finally {
    updatingIndex.value = false;
  }
  if (unmounted) return;
  if (added) {
    waitingForDrive.value = letter;
    indexPhase.value = "starting";
  }
  if (added === false) indexNotice = `${letter}: 盘已在索引设置中。若索引仍在建立，请稍后再次搜索。`;
  if (added || searchAfterIndex) search(indexNotice);
  else notice.value = indexNotice;
}

function refreshOnFocus() {
  loadDrives();
  if (refreshAfterSettings) {
    refreshAfterSettings = false;
    search();
  }
}

function formatSize(bytes: number | null) {
  if (bytes == null) return "—";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  const power = bytes ? Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024))) : 0;
  return `${(power ? decimal : number).format(bytes / 1024 ** power)} ${units[power]}`;
}

onMounted(() => {
  listObserver = new ResizeObserver(() => { viewportHeight.value = list.value?.clientHeight ?? 0; });
  if (list.value) listObserver.observe(list.value);
  input.value?.focus();
  loadDrives();
  search();
  window.addEventListener("focus", refreshOnFocus);
});
onBeforeUnmount(() => {
  unmounted = true;
  request++;
  previews.cancel();
  clearSearchTimers();
  listObserver?.disconnect();
  window.removeEventListener("focus", refreshOnFocus);
});
</script>

<template>
  <main class="local-search" @click="menu = null" @keydown="handleKeys" @keydown.esc="menu = null">
    <header class="search-header">
      <img class="search-logo" :src="searchIcon" alt="" />
      <form class="search-form" role="search" @submit.prevent="search()">
        <select v-model="drive" class="inset-select drive-select" aria-label="搜索磁盘" :disabled="updatingIndex">
          <option value="">全部磁盘</option>
          <option v-for="letter in drives" :key="letter" :value="letter">{{ letter }}:</option>
        </select>
        <input ref="input" v-model="query" type="search" aria-label="本地搜索" placeholder="输入文件名、文件夹或路径"
          maxlength="1024" spellcheck="false" />
        <button class="search-submit" type="submit">搜索</button>
      </form>
      <button class="control index-settings" type="button" :disabled="openingIndexSettings || updatingIndex"
        @click="indexSettings">索引设置</button>
    </header>

    <div class="workspace" :class="{ 'with-preview': showPreview }">
      <nav class="categories" aria-label="文件类型">
        <button v-for="[value, label] in categories" :key="value" type="button" :aria-pressed="category === value"
          @click="category = value">{{ label }}</button>
      </nav>

      <section class="results" aria-label="文件搜索结果" :aria-busy="busy || loadingMore">
        <p v-if="notice && (rows.length || progress)" class="results-notice" role="status">{{ notice }}</p>
        <div ref="list" class="results-scroll" :tabindex="rows.length ? 0 : -1" @scroll.passive="onListScroll"
          @keydown.up.self.prevent="moveSelection(firstVisible)" @keydown.down.self.prevent="moveSelection(firstVisible)">
          <table v-if="rows.length" :style="{ '--result-row-height': `${rowHeight}px` }"
            :aria-rowcount="Math.max(total, rows.length) + 1">
            <colgroup><col /><col class="size-column" /><col class="date-column" /></colgroup>
            <thead><tr aria-rowindex="1"><th scope="col">名称与路径</th><th scope="col">大小</th><th scope="col">修改时间</th></tr></thead>
            <tbody>
              <tr v-if="renderStart" class="result-spacer" aria-hidden="true">
                <td colspan="3" :style="{ height: `${renderStart * rowHeight}px` }"></td>
              </tr>
              <tr v-for="(row, index) in visibleRows" :key="row.path" class="result-row"
                :data-index="renderStart + index" :aria-rowindex="rowOffset + renderStart + index + 2"
                :aria-selected="selected?.path === row.path"
                tabindex="-1" @click="selected = row" @focus="selected = row"
                @dblclick="fileAction('open', row)" @contextmenu.prevent="openMenu($event, row)"
                @keydown.up.prevent="moveSelection(renderStart + index - 1)"
                @keydown.down.prevent="moveSelection(renderStart + index + 1)">
                <td>
                  <div class="file-name"><span class="file-mark" :class="{ folder: row.directory }" aria-hidden="true"></span>
                    <div class="file-label"><strong :title="row.name">{{ row.name }}</strong><small :title="row.path">{{ row.path }}</small></div>
                  </div>
                </td>
                <td>{{ formatSize(row.size) }}</td><td>{{ row.modifiedAt == null ? "—" : date.format(row.modifiedAt) }}</td>
              </tr>
              <tr v-if="renderEnd < rows.length" class="result-spacer" aria-hidden="true">
                <td colspan="3" :style="{ height: `${(rows.length - renderEnd) * rowHeight}px` }"></td>
              </tr>
            </tbody>
          </table>
          <IndexProgress v-else-if="progress" :phase="progress" :drive="drive"
            @stop="stopWaiting('已停止等待。点击「搜索」可再次查询。')" />
          <div v-else class="empty-results">
            <p role="status">{{ busy || loadingMore ? "正在搜索…" : notice || loadError || "没有匹配结果" }}</p>
            <template v-if="suggestNtfs && !busy">
              <p>请在「索引 → NTFS」中检查 {{ drive }}: 盘。若服务未启用，可在「常规」中启用 Everything 服务（需管理员授权）。</p>
              <button class="search-submit" type="button" :disabled="openingIndexSettings" @click="indexSettings">设置 NTFS 快速索引</button>
            </template>
            <button v-if="canIndexDrive && !busy && !updatingIndex && drive !== waitingForDrive" type="button"
              class="control" @click="indexSelectedDrive">{{ suggestNtfs ? "按文件夹扫描整盘（较慢）" : `将 ${drive}: 盘加入索引` }}</button>
          </div>
        </div>
      </section>

      <aside v-if="showPreview" class="preview" aria-label="文件预览">
        <h2>预览</h2>
        <template v-if="selected">
          <strong class="preview-name">{{ selected.name }}</strong>
          <p class="preview-path">{{ selected.path }}</p>
          <img v-if="preview?.kind === 'image'" :src="preview.url" :alt="selected.name" />
          <template v-else-if="preview?.kind === 'text'"><pre>{{ preview.content }}</pre><p v-if="preview.truncated">仅显示文件开头</p></template>
          <p v-else class="preview-status">{{ previewBusy ? "正在读取…" : preview?.kind === "error" ? preview.message : "此项目可直接打开查看" }}</p>
          <div class="preview-actions">
            <button v-if="preview?.kind === 'error'" class="control" type="button" @click="refreshPreview">重试预览</button>
            <button class="control" type="button" @click="fileAction('open')">打开</button>
            <button class="control" type="button" @click="fileAction('locate')">所在位置</button>
          </div>
        </template>
        <p v-else class="preview-status">选择要预览的结果</p>
      </aside>
    </div>

    <footer class="search-footer">
      <select v-model="order" class="inset-select" aria-label="排序方式"><option v-for="[value, label] in orders" :key="value" :value="value">{{ label }}</option></select>
      <label class="preview-toggle"><input v-model="showPreview" type="checkbox" /> 文件预览</label>
      <div class="result-summary">
        <span v-if="loadError && rows.length" class="load-error" role="status">{{ loadError }}</span>
        <span v-else-if="loadingMore" role="status">正在加载更多…</span>
        <button v-if="loadError" class="control" type="button" :disabled="busy || updatingIndex" @click="loadMore(retryDirection)">重试</button>
        <span v-if="!progress" class="result-count" aria-live="polite">共 {{ number.format(total) }} 条结果</span>
      </div>
    </footer>

    <div v-if="menu" class="result-menu" :style="{ left: `${menu.x}px`, top: `${menu.y}px` }" @click.stop>
      <button type="button" @click="fileAction('open')"><MenuActionIcon name="open" />打开</button>
      <button type="button" @click="fileAction('locate')"><MenuActionIcon name="folder" />打开所在位置</button>
    </div>
  </main>
</template>

<style scoped>
.local-search {
  --surface: light-dark(#fff, #202a39);
  --canvas: light-dark(#f1f5fa, #16202e);
  --line: light-dark(#dae3ee, #364456);
  --ink: light-dark(#16263e, #edf3fc);
  --muted: light-dark(#53647c, #aab9cc);
  --accent: light-dark(#264a85, #a8c9ff);
  --active: light-dark(#e5efff, #304465);
  height: 100%;
  display: grid;
  grid-template-rows: auto minmax(0, 1fr) auto;
  color: var(--ink);
  background: var(--canvas);
  font-size: 13px;
}
.search-header, .search-footer { display: flex; align-items: center; gap: 12px; padding: 11px 16px; background: var(--surface); }
.search-header { border-bottom: 1px solid var(--line); }
.search-logo { width: 38px; height: 38px; flex: none; }
.search-form { flex: 1; display: flex; gap: 8px; min-width: 0; }
.drive-select { flex: none; min-inline-size: 7em; }
.search-form input { flex: 1; min-width: 0; color: var(--ink); min-height: 36px; background: var(--canvas); border: 1px solid var(--line); border-radius: 8px; padding-inline: 12px; font: inherit; }
.search-submit { flex: none; color: #fff; background: #25477e; }
.search-submit:hover { background: #345b9a; }
.control { color: var(--ink); background: var(--surface); border: 1px solid var(--line); border-radius: 7px; min-height: 30px; padding: 4px 10px; white-space: nowrap; font: inherit; }
.control:hover:enabled { background: var(--active); }
.control:disabled { opacity: .48; cursor: default; }
.search-submit, .index-settings { min-height: 36px; padding-inline: 16px; border-radius: 8px; font-weight: 600; }
.workspace { display: grid; min-height: 0; grid-template-columns: 126px minmax(0, 1fr); }
.workspace.with-preview { grid-template-columns: 126px minmax(0, 1fr) minmax(190px, 27%); }
.categories { padding: 12px 9px; overflow: auto; border-right: 1px solid var(--line); }
.categories button { width: 100%; display: block; padding: 8px 11px; border-radius: 7px; color: var(--muted); text-align: left; font: inherit; }
.categories button:hover, .categories button[aria-pressed='true'] { color: var(--accent); background: var(--active); }
.categories button[aria-pressed='true'] { font-weight: 600; }
.results { display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--surface); }
.results-scroll { flex: 1; min-height: 0; overflow: auto; overflow-anchor: none; }
.results table { border-spacing: 0; table-layout: fixed; width: 100%; }
.results :is(th, td) { padding-inline: 11px; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.results th { position: sticky; z-index: 1; top: 0; padding-block: 8px; background: var(--surface); border-bottom: 1px solid var(--line); color: var(--muted); font-size: 12px; font-weight: 600; }
.result-row td { height: var(--result-row-height); border-bottom: 1px solid var(--line); cursor: default; }
.result-row:hover, .result-row[aria-selected='true'] { background: var(--active); }
.results .result-spacer td { padding: 0; }
.results td:nth-child(n+2) { color: var(--muted); font-size: 12px; font-variant-numeric: tabular-nums; }
.size-column { width: 84px; }
.date-column { width: 144px; }
.file-name { display: flex; align-items: center; gap: 10px; }
.file-label { flex: 1; min-width: 0; }
.file-label :is(strong, small) { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.file-label strong { font-weight: 560; }
.file-label small { margin-top: 3px; color: var(--muted); font-size: 11px; }
.file-mark { flex: none; width: 17px; height: 22px; border: 1px solid var(--accent); border-radius: 4px 6px 4px 4px; background: var(--active); }
.file-mark.folder { width: 21px; height: 17px; border-color: #be872d; border-radius: 3px; background: #f3c974; }
.empty-results, .results-notice { margin: 0; padding: 26px 16px; text-align: center; color: var(--muted); }
.empty-results button { margin: 4px; min-height: 36px; }
.results-notice { padding: 10px; }
.preview { overflow: auto; min-width: 0; padding: 14px; border-left: 1px solid var(--line); background: var(--canvas); overflow-wrap: anywhere; }
.preview h2 { margin: 0 0 14px; font-size: 13px; color: var(--accent); }
.preview img { width: 100%; max-height: 320px; object-fit: contain; }
.preview pre { white-space: pre-wrap; margin: 0; user-select: text; }
.preview-path, .preview-status { color: var(--muted); font-size: 12px; }
.preview-actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 12px; }
.search-footer { flex-wrap: wrap; gap: 9px 15px; border-top: 1px solid var(--line); }
.search-footer select { min-inline-size: 10em; }
.preview-toggle, .result-summary { display: flex; align-items: center; gap: 8px; }
.result-summary { margin-left: auto; min-width: 0; color: var(--muted); }
.load-error { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.result-count { white-space: nowrap; font-variant-numeric: tabular-nums; }
.result-menu { position: absolute; z-index: 3; width: 160px; padding: 4px; border: 1px solid var(--line); border-radius: 8px; background: var(--surface); box-shadow: 0 8px 24px rgb(0 0 0 / 18%); }
.result-menu button { width: 100%; display: flex; align-items: center; gap: 8px; text-align: left; padding: 7px 9px; border-radius: 5px; color: var(--ink); }
.result-menu button:hover { background: var(--active); }
:is(button, select, input, tr):focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
@media (max-width: 800px) {
  .workspace { grid-template-columns: 95px minmax(0, 1fr); }
  .workspace.with-preview { grid-template-columns: 95px minmax(0, 1fr) 190px; }
  .with-preview .date-column { width: 110px; }
  .results :is(th, td) { padding-inline: 7px; }
}
</style>
