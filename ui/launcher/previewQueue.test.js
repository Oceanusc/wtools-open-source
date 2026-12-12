import assert from "node:assert/strict";
import { test } from "node:test";
import { createPreviewQueue } from "./previewQueue.ts";

test("debounces, bounds concurrent reads and drops stale previews", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const calls = [];
  const results = [];
  const jobs = [];
  const queue = createPreviewQueue((path) => {
    calls.push(path);
    const job = Promise.withResolvers();
    jobs.push(job);
    return job.promise;
  });
  const select = (path) => queue.schedule(path, (v) => results.push(v), (e) => results.push(e));
  select("a");
  select("b");
  t.mock.timers.tick(120);
  select("c");
  t.mock.timers.tick(120);
  select("obsolete");
  t.mock.timers.tick(120);
  select("d");
  t.mock.timers.tick(120);
  assert.deepEqual(calls, ["b", "c"]);
  jobs[0].reject("stale");
  await Promise.resolve();
  assert.deepEqual(calls, ["b", "c", "d"]);
  jobs[2].resolve("latest");
  await Promise.resolve();
  select("e");
  t.mock.timers.tick(120);
  select("f");
  queue.cancel();
  jobs[3].resolve("cancelled");
  jobs[1].resolve("stale");
  await Promise.resolve();
  t.mock.timers.tick(120);
  assert.deepEqual(calls, ["b", "c", "d", "e"]);
  assert.deepEqual(results, ["latest"]);
});

test("a slow read cannot block the next preview or overwrite a timeout", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const slow = Promise.withResolvers();
  const results = [];
  const queue = createPreviewQueue((path) => path === "fast" ? Promise.resolve(path) : slow.promise);
  const capture = (value) => results.push(value);
  for (const path of ["slow", "fast", "slow", "queued"]) {
    queue.schedule(path, capture, capture);
    t.mock.timers.tick(120);
    await Promise.resolve();
  }
  assert.deepEqual(results, ["fast"]);
  t.mock.timers.tick(8000); // The queued selection now starts.
  t.mock.timers.tick(8000); // Its own deadline expires.
  slow.resolve("late");
  await Promise.resolve();
  assert.deepEqual(results, ["fast", "文件预览超时，请稍后重试。"]);
});

test("two stuck reads release their slots and late callbacks cannot consume new slots", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const jobs = [];
  const calls = [];
  const results = [];
  const queue = createPreviewQueue((path) => {
    calls.push(path);
    const job = Promise.withResolvers();
    jobs.push(job);
    return job.promise;
  });
  const capture = (value) => results.push(value);
  function select(path) {
    queue.schedule(path, capture, capture);
    t.mock.timers.tick(120);
  }
  select("a");
  select("b");
  select("c");
  t.mock.timers.tick(8000);
  assert.deepEqual(calls, ["a", "b", "c"]);
  select("d");
  jobs[0].resolve("late");
  jobs[1].reject("late");
  await Promise.resolve();
  select("e");
  assert.deepEqual(calls, ["a", "b", "c", "d"]);
  jobs[2].resolve("stale");
  await Promise.resolve();
  jobs[4].resolve("recovered");
  await Promise.resolve();
  assert.deepEqual(results, ["recovered"]);
});
