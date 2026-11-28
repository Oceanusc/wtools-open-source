import assert from "node:assert/strict";
import { test } from "node:test";
import { createSettingsCollectionQueue } from "./settingsCollectionQueue.js";

test("bursts share pending reads without skipping a change during a read or across a write", async () => {
  let release;
  let value = 0;
  const calls = [];
  const queue = createSettingsCollectionQueue({
    read: async () => {
      const snapshot = value;
      calls.push("read " + snapshot);
      if (calls.length === 1) await new Promise((resolve) => { release = resolve; });
      return snapshot;
    },
    write: async (next) => { calls.push("write " + next); return value = next; },
    apply() {}, report() {}, setBusy() {},
  });
  const first = queue.load();
  assert.equal(queue.load(), first);
  await Promise.resolve();
  value = 1;
  const refresh = queue.load();
  assert.notEqual(refresh, first);
  assert.equal(queue.load(), refresh);
  const write = queue.mutate((current) => current + 1);
  const afterWrite = queue.load();
  assert.notEqual(afterWrite, refresh);
  release();
  await Promise.all([first, refresh, write, afterWrite]);
  assert.deepEqual(calls, ["read 0", "read 1", "write 2", "read 2"]);
});

test("combines queued toggles and removals against the latest saved list", async () => {
  let finishFirst;
  const first = new Promise((resolve) => { finishFirst = resolve; });
  let applied;
  let writes = 0;
  const queue = createSettingsCollectionQueue({
    read: async () => [{ id: "a", enabled: false }, { id: "b", enabled: false }],
    write: async (next) => { if (++writes === 1) await first; return next; },
    apply: (next) => { applied = next; }, report: () => {}, setBusy: () => {},
  });
  await queue.load();
  const toggle = (id) => (items) => items.map((item) => item.id === id ? { ...item, enabled: !item.enabled } : item);
  const requests = [queue.mutate(toggle("a")), queue.mutate(toggle("b")),
    queue.mutate((items) => items.filter((item) => item.id !== "a"))];
  finishFirst();
  await Promise.all(requests);
  assert.deepEqual(applied, [{ id: "b", enabled: true }]);
});

test("failed write preserves saved items and later operations still succeed", async () => {
  let applied;
  const errors = [];
  let writes = 0;
  const queue = createSettingsCollectionQueue({
    read: async () => [{ id: "original" }],
    write: async (next) => { if (++writes === 1) throw Error("disk full"); return next; },
    apply: (next) => { applied = next; }, report: (error) => errors.push(error), setBusy: () => {},
  });
  await queue.load();
  const failed = queue.mutate((items) => [...items, { id: "failed" }]);
  const saved = queue.mutate((items) => [...items, { id: "saved" }]);
  assert.equal(await failed, false);
  assert.equal(await saved, true);
  assert.equal(errors.length, 1);
  assert.deepEqual(applied, [{ id: "original" }, { id: "saved" }]);
});
