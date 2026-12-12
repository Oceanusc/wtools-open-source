import assert from "node:assert/strict";
import { test } from "node:test";
import { analyzeImage, releaseIconCache } from "../shared/appearance-adapter.js";

test("shares decoding, retries errors, retains hot icons and releases cached work", async (t) => {
  const calls = new Map();
  const original = globalThis.Image;
  t.after(() => {
    releaseIconCache();
    if (original) globalThis.Image = original;
    else delete globalThis.Image;
    delete globalThis.document;
  });
  globalThis.document = { createElement: () => ({ getContext: () => null }) };
  globalThis.Image = class {
    async decode() {
      calls.set(this.src, (calls.get(this.src) ?? 0) + 1);
      if (this.src === "broken") throw Error("decode");
    }
  };
  await Promise.all([analyzeImage("broken"), analyzeImage("broken")]);
  assert.equal(calls.get("broken"), 1);
  await analyzeImage("broken");
  assert.equal(calls.get("broken"), 2);
  for (let i = 0; i < 256; i++) await analyzeImage(String(i));
  await analyzeImage("0");
  await analyzeImage("new");
  await analyzeImage("0");
  await analyzeImage("1");
  assert.equal(calls.get("0"), 1);
  assert.equal(calls.get("1"), 2);
  releaseIconCache();
  await analyzeImage("0");
  assert.equal(calls.get("0"), 2);
});
