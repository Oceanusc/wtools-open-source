import assert from "node:assert/strict";
import { test } from "node:test";
import { createSSRApp, ref } from "vue";
import { renderToString } from "vue/server-renderer";
import { launcherHost } from "../host/launcher.ts";
import { useLauncherSearch } from "./useLauncherSearch.js";

test("new searches bypass pending work, discard stale results and recover from failure", async (t) => {
  const jobs = [];
  const errors = [];
  const query = ref("old");
  let search;
  globalThis.window = { __TAURI__: { core: { invoke(command, args) {
    if (command !== "search") return Promise.resolve();
    const job = Promise.withResolvers();
    jobs.push({ ...job, ...args });
    return job.promise;
  } } } };
  t.after(() => {
    search?.releaseCaches();
    delete globalThis.window;
  });
  await renderToString(createSSRApp({
    setup() {
      search = useLauncherSearch({
        view: ref("launch"), query, isSettings: ref(false), isGrid: ref(false),
        onResults: () => {}, report: (message) => errors.push(message),
      });
      return () => null;
    },
  }));
  const old = search.refresh();
  await Promise.resolve();
  query.value = "new";
  const current = search.refresh();
  await Promise.resolve();
  assert.deepEqual(jobs.map((job) => job.query), ["old", "new"]);
  assert.equal(jobs[0].page, jobs[1].page);
  assert.ok(jobs[1].requestId > jobs[0].requestId);
  jobs[1].resolve({ rows: ["latest"], revision: 2 });
  await current;
  jobs[0].resolve({ rows: ["stale"], revision: 1 });
  await old;
  assert.deepEqual(search.rows.value, ["latest"]);
  // A new query invalidates the visible rows before its response arrives.
  const icons = Promise.withResolvers();
  const calls = t.mock.method(launcherHost, "rowIcons", () => icons.promise);
  const loading = search.loadIcons(Array.from({ length: 25 }, (_, i) => i));
  const failed = search.refresh();
  icons.resolve([[0, []]]);
  await loading;
  assert.equal(calls.mock.callCount(), 1);
  assert.deepEqual(search.icons.value, {});
  await Promise.resolve();
  jobs[2].reject("failed");
  await failed;
  assert.deepEqual(search.rows.value, []);
  assert.deepEqual(errors, ["failed"]);
  assert.equal(search.withCurrentResults(() => true), undefined);
  const retry = search.refresh();
  await Promise.resolve();
  jobs[3].resolve({ rows: ["ok"], revision: 3 });
  await retry;
  assert.equal(search.withCurrentResults((revision) => revision), 3);
});

test("Enter waits for the selected result once and never follows a replaced or cancelled search", async (t) => {
  const query = ref("one");
  const view = ref("launch");
  let search;
  let selection;
  let job;
  const launches = [];
  const enter = () => search.onEnter((revision) => launches.push([revision, selection]));
  t.mock.method(launcherHost, "search", () => job.promise);
  t.mock.method(launcherHost, "searchMainPush", async () => {});
  await renderToString(createSSRApp({
    setup() {
      search = useLauncherSearch({
        view, query, isGrid: ref(false), isSettings: ref(false),
        onResults() { selection = search.rows.value[0]; }, report: assert.fail,
      });
      return () => null;
    },
  }));
  t.after(() => search.releaseCaches());

  job = Promise.withResolvers();
  const waiting = search.refresh();
  const queued = enter();
  enter();
  assert.deepEqual(launches, []);
  job.resolve({ rows: ["one"], revision: 1 });
  await Promise.all([waiting, queued]);
  assert.deepEqual(launches, [[1, "one"]]);

  for (const cancel of [
    () => { query.value = "two"; },
    () => { view.value = "history"; },
    () => search.cancelEnter(),
    () => search.refresh(),
    () => search.releaseCaches(),
  ]) {
    view.value = "launch";
    job = Promise.withResolvers();
    const pending = search.refresh();
    const action = enter();
    const replacement = cancel();
    job.resolve({ rows: ["other"], revision: 2 });
    await Promise.all([pending, action, replacement]);
  }
  assert.deepEqual(launches, [[1, "one"]]);
});

test("icon retry follows the latest viewport and stops after one retry", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const calls = [];
  t.mock.method(launcherHost, "rowIcons", async ({ indices }) => {
    calls.push(indices);
    throw Error("unavailable");
  });
  t.mock.method(launcherHost, "search", async () => ({ revision: 1, rows: [] }));
  t.mock.method(launcherHost, "searchMainPush", async () => {});
  let search;
  await renderToString(createSSRApp({
    setup() {
      search = useLauncherSearch({
        view: ref("launch"), query: ref(""), isGrid: ref(false), isSettings: ref(false),
        onResults() {}, report: assert.fail,
      });
      return () => null;
    },
  }));
  await search.refresh();
  const work = search.loadIcons([1]);
  await search.loadIcons([2]);
  t.mock.timers.tick(150);
  await work;
  assert.deepEqual(calls, [[1], [2]]);
  const obsolete = search.loadIcons([3]);
  await Promise.resolve();
  search.releaseCaches();
  t.mock.timers.tick(150);
  await obsolete;
  assert.deepEqual(calls, [[1], [2], [3]]);
});

test("background refresh captures selection before replacing rows", async (t) => {
  const old = { kind: "app", selectionKey: "notes" };
  const next = { kind: "app", selectionKey: "other" };
  const calls = [];
  let search;
  t.mock.method(launcherHost, "search", async () => ({ rows: [next, old], revision: 2 }));
  t.mock.method(launcherHost, "searchMainPush", async () => {});
  await renderToString(createSSRApp({
    setup() {
      search = useLauncherSearch({
        view: ref("launch"), query: ref("n"), isGrid: ref(false), isSettings: ref(false),
        getSelection: () => search.rows.value[0]?.selectionKey,
        onResults: (keep, key) => calls.push([keep, key, search.rows.value[0].selectionKey]),
        report: assert.fail,
      });
      return () => null;
    },
  }));
  t.after(() => search.releaseCaches());
  search.model.value = { rows: [old], revision: 1 };
  await search.refresh(true);
  await search.refresh();
  assert.deepEqual(calls, [[true, "notes", "other"], [false, null, "other"]]);
});
