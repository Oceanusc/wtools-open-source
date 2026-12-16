import assert from "node:assert/strict";
import { test } from "node:test";
import { createSettingsSaveQueue } from "./settingsSaveQueue.js";
import { createAppearanceReader } from "./appearanceImages.js";

test("keeps queued image changes through scalar writes, cancellation and clearing", async () => {
  const read = createAppearanceReader();
  const { queue, applied } = fixture((config) => read(config));
  queue.run(() => read({ wallpaperDataUrl: "wall", avatarDataUrl: "old" }));
  queue.run(() => read({ avatarDataUrl: "new" }));
  queue.run(() => read(null));
  await queue.save({ windowOpacity: 0.8 });
  assert.deepEqual(applied, [{ wallpaperDataUrl: "wall", avatarDataUrl: "new", windowOpacity: 0.8 }]);
  await queue.save({ wallpaperDataUrl: null });
  assert.deepEqual(applied.at(-1), { wallpaperDataUrl: null, avatarDataUrl: "new" });
});

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

function fixture(save) {
  const applied = [];
  const errors = [];
  const busy = [];
  const queue = createSettingsSaveQueue({
    save,
    apply: (snapshot) => applied.push(snapshot),
    report: (error) => errors.push(error),
    setBusy: (value) => busy.push(value),
    reload: async () => ({ saved: true }),
  });
  return { queue, applied, errors, busy };
}

test("keeps edits made during a save and merges waiting patches", async () => {
  const first = deferred();
  const second = deferred();
  const calls = [];
  const { queue, applied, busy } = fixture((config) => {
    calls.push(config);
    return calls.length === 1 ? first.promise : second.promise;
  });
  const work = queue.save({ color: "blue" });
  await Promise.resolve();
  queue.save({ color: "red" });
  queue.save({ opacity: 0.5 });
  first.resolve({ color: "blue", opacity: 1 });
  await new Promise((done) => setImmediate(done));
  assert.deepEqual(calls, [{ color: "blue" }, { color: "red", opacity: 0.5 }]);
  assert.deepEqual(applied, []);
  second.resolve({ color: "red", opacity: 0.5 });
  await work;
  assert.deepEqual(applied, [{ color: "red", opacity: 0.5 }]);
  assert.deepEqual(busy, [true, false]);
});

test("continues queued edits after failure and accepts later saves", async () => {
  const first = deferred();
  const calls = [];
  const { queue, applied, errors } = fixture(async (config) => {
    calls.push(config);
    if (calls.length === 1) return first.promise;
    return config;
  });
  const work = queue.save({ color: "blue" });
  await Promise.resolve();
  queue.save({ color: "red" });
  first.reject(new Error("disk write failed"));
  await work;
  assert.equal(errors.length, 1);
  assert.deepEqual(applied, [{ color: "red" }]);
  await queue.save({ color: "green" });
  assert.deepEqual(applied.at(-1), { color: "green" });
});

test("reloads persisted state when the last write fails", async () => {
  const { queue, applied, errors, busy } = fixture(async () => { throw Error("disk full"); });
  await queue.save({ color: "blue" });
  assert.equal(errors.length, 1);
  assert.equal(errors[0], "设置保存失败，disk full");
  assert.deepEqual(applied, [{ saved: true }]);
  assert.deepEqual(busy, [true, false]);
});

test("orders file selection and queued appearance writes", async () => {
  const picker = deferred();
  const calls = [];
  const { queue, applied } = fixture(async (config) => {
    calls.push(config);
    return { hasWallpaper: true, ...config };
  });
  const work = queue.run(() => picker.promise);
  await Promise.resolve();
  queue.save({ color: "red" });
  assert.deepEqual(calls, []);
  picker.resolve({ hasWallpaper: true });
  await work;
  assert.deepEqual(applied, [{ hasWallpaper: true, color: "red" }]);
});
