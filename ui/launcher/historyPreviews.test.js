import assert from "node:assert/strict";
import { test } from "node:test";
import { createHistoryPreviews } from "./historyPreviews.js";

const records = (count) => Array.from({ length: count }, (_, index) => ({
  index, id: String(index), deferred: true,
}));

test("a missing image can be retried independently of the rest of the batch", async () => {
  const [image, text] = records(2);
  image.kind = "image";
  let available = false;
  const queue = createHistoryPreviews(async () => [
    { id: image.id, deferred: false, image: available ? "png" : undefined },
    { id: text.id, deferred: false, text: "ok" },
  ], () => 1);
  queue.request(image);
  queue.request(text);
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(image.failed && image.deferred);
  assert.equal(text.text, "ok");
  available = true;
  queue.request(image);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(image.image, "png");
  assert.equal(image.failed, false);
});

test("batches visible records, deduplicates and rejects stale previews", async () => {
  const calls = [];
  let revision = 1;
  const queue = createHistoryPreviews((args) => {
    const job = Promise.withResolvers();
    calls.push({ ...args, ...job });
    return job.promise;
  }, () => revision);
  const rows = records(11);
  rows.forEach(queue.request);
  queue.request(rows[0]);
  await Promise.resolve();
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].indices, [0, 1, 2, 3, 4, 5, 6, 7]);
  calls[0].resolve(rows.slice(0, 8).map(({ id }) => ({ id, deferred: false })));
  await Promise.resolve();
  assert.equal(rows[0].deferred, false);
  assert.deepEqual(calls[1].indices, [8, 9, 10]);
  revision++;
  queue.clear();
  const [next] = records(1);
  queue.request(next);
  calls[1].resolve([{ id: "8", image: "old" }]);
  await Promise.resolve();
  assert.equal(rows[8].image, undefined);
  assert.equal(calls[2].revision, 2);
  calls[2].resolve([{ id: "0", image: "new", deferred: false }]);
  await Promise.resolve();
  assert.equal(next.image, "new");
});

test("allows retry after failure and skips cancelled work", async () => {
  let calls = 0;
  const queue = createHistoryPreviews(async () => {
    if (++calls === 1) throw Error("failed");
    return [{ id: "0", deferred: false }];
  }, () => 1);
  const [row] = records(1);
  queue.request(row);
  queue.clear();
  await Promise.resolve();
  assert.equal(calls, 0);
  queue.request(row);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(row.failed, true);
  queue.request(row);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(row.deferred, false);
  assert.equal(row.failed, false);
});

test("drops queued offscreen images and lets a new search bypass stale work", async () => {
  const calls = [];
  let revision = 1;
  const queue = createHistoryPreviews(({ indices }) => {
    const job = Promise.withResolvers();
    calls.push({ indices, ...job });
    return job.promise;
  }, () => revision);
  const rows = records(10);
  rows.forEach(queue.request);
  await Promise.resolve();
  queue.cancel(rows[8]);
  assert.equal(rows[8].pending, false);
  calls[0].resolve([]);
  await Promise.resolve();
  assert.deepEqual(calls[1].indices, [9]);
  revision++;
  queue.clear();
  const [next] = records(1);
  queue.request(next);
  await Promise.resolve();
  assert.equal(calls.length, 3);
  calls[2].resolve([{ id: "0", deferred: false }]);
  calls[1].resolve([]);
  await Promise.resolve();
  assert.equal(next.deferred, false);
  assert.equal(rows[9].failed, false);
});

test("a timed out response cannot overwrite a retry in the same search", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const slow = Promise.withResolvers();
  let calls = 0;
  const queue = createHistoryPreviews(() => ++calls === 1 ? slow.promise :
    Promise.resolve([{ id: "0", text: "fresh", deferred: false }]), () => 1);
  const [row] = records(1);
  queue.request(row);
  await Promise.resolve();
  t.mock.timers.tick(8000);
  assert.equal(row.failed, true);
  queue.request(row);
  await Promise.resolve();
  slow.resolve([{ id: "0", text: "stale" }]);
  await Promise.resolve();
  assert.equal(row.text, "fresh");
});
