import assert from "node:assert/strict";
import { test } from "node:test";
import { addPage, createEngineWait, withPageTimeout } from "./resultPages.ts";

const page = (index) => ({
  pageSize: 60,
  rows: Array.from({ length: 60 }, (_, i) => ({ path: String(index * 60 + i) })),
});

test("page cache evicts and reloads both ends while preserving live overlaps", () => {
  let result = addPage([], 0, page(0));
  for (let index = 1; index <= 40; index++) {
    result = addPage(result.pages, index, page(index));
    assert.ok(result.rows.length <= 600);
  }
  assert.equal(result.offset, 31 * 60);
  const previous = page(30);
  previous.rows[59] = page(31).rows[0];
  result = addPage(result.pages, 30, previous);
  assert.equal(result.offset, 30 * 60);
  assert.equal(result.rows.length, 599);
  assert.equal(result.pages.at(-1).index, 39);
  assert.equal(result.rows.filter(row => row.path === "1860").length, 1);
});

test("a responsive build resets the unresponsive deadline", () => {
  const expired = createEngineWait();
  assert.equal(expired("unresponsive", 0), false);
  assert.equal(expired("unresponsive", 89_999), false);
  assert.equal(expired("indexing", 90_000), false);
  assert.equal(expired("indexing", 600_000), false);
  assert.equal(expired("unresponsive", 605_000), false);
  assert.equal(expired("unresponsive", 695_000), true);
});

test("a late page cannot replace a successful retry", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const old = Promise.withResolvers();
  const first = withPageTimeout(old.promise, 15_000);
  t.mock.timers.tick(15_000);
  await assert.rejects(first, /超时/);
  const retry = withPageTimeout(Promise.resolve("current"), 15_000);
  old.resolve("late");
  assert.equal(await retry, "current");
});
