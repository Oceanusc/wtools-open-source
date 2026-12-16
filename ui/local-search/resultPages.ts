import type { FileMatch, FilePage } from "../host/localSearch";

export interface CachedPage {
  index: number;
  rows: FileMatch[];
}

const pageLimit = 10;

export function addPage(current: CachedPage[], index: number, page: FilePage) {
  const incoming = { index, rows: page.rows };
  const pages = current.length && index < current[0].index
    ? [incoming, ...current].slice(0, pageLimit)
    : [...current, incoming].slice(-pageLimit);
  // Live index updates may shift a path across adjacent pages.
  const seen = new Set<string>();
  const rows: FileMatch[] = [];
  for (const block of pages) {
    for (const row of block.rows) {
      if (seen.has(row.path)) continue;
      seen.add(row.path);
      rows.push(row);
    }
  }
  return { pages, rows, offset: pages[0].index * page.pageSize };
}

export async function withPageTimeout<T>(request: Promise<T>, timeout: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const deadline = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error("分页请求超时，请重试。")), timeout);
  });
  try {
    return await Promise.race([request, deadline]);
  } finally {
    clearTimeout(timer);
  }
}

// A responsive index build has no overall deadline.
export function createEngineWait() {
  let since: number | undefined;
  return (status: FilePage["status"], now: number) => {
    if (status !== "unresponsive") {
      since = undefined;
      return false;
    }
    since ??= now;
    return now - since >= 90_000;
  };
}
