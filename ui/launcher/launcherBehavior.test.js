import assert from "node:assert/strict";
import { test } from "node:test";
import { createLauncherBehavior } from "./launcherBehavior.js";

function fixture(settings = {}) {
  const state = { view: "launch", clears: 0, returns: 0, sleeps: 0 };
  const config = { autoClear: "never", autoBackToSearch: "never", mainWindowSleep: false, ...settings };
  const behavior = createLauncherBehavior({
    getSettings: () => config,
    getView: () => state.view,
    clearQuery: () => { state.clears++; },
    returnToSearch: () => { state.returns++; state.view = "launch"; },
    releaseCaches: () => { state.sleeps++; },
  });
  return { state, config, behavior };
}

test("clears after two minutes hidden and cancels clearing on resume", (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  const { state, behavior } = fixture({ autoClear: "2m" });
  behavior.onHidden();
  t.mock.timers.tick(119_999);
  assert.equal(state.clears, 0);
  t.mock.timers.tick(1);
  assert.equal(state.clears, 1);
  behavior.onShown(true);
  behavior.onHidden();
  behavior.onShown(true);
  t.mock.timers.tick(120_000);
  assert.equal(state.clears, 1);
  behavior.dispose();
});

test("returns to search according to elapsed hidden time and never", (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  const { state, config, behavior } = fixture({ autoBackToSearch: "30s" });
  state.view = "settings";
  behavior.onHidden();
  t.mock.timers.tick(29_999);
  behavior.onShown(true);
  assert.equal(state.returns, 0);
  behavior.onHidden();
  t.mock.timers.tick(30_000);
  behavior.onShown(true);
  assert.equal(state.returns, 1);
  state.view = "history";
  config.autoBackToSearch = "never";
  behavior.onHidden();
  t.mock.timers.tick(600_000);
  behavior.onShown(true);
  assert.equal(state.view, "history");
});

test("repeated blur does not restart sleep and showing cancels it", (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  const { state, behavior } = fixture({ mainWindowSleep: true, mainWindowSleepSeconds: 10 });
  behavior.onHidden();
  t.mock.timers.tick(5000);
  behavior.onHidden();
  t.mock.timers.tick(5000);
  assert.equal(state.sleeps, 1);
  behavior.onShown(true);
  behavior.onHidden();
  behavior.onShown(true);
  t.mock.timers.tick(10_000);
  assert.equal(state.sleeps, 1);
});

test("a hidden startup sleeps without a blur and a late visibility reply cannot override show", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  const settings = { mainWindowSleep: true, mainWindowSleepSeconds: 10 };
  const hidden = fixture(settings);
  const visible = fixture(settings);
  const racing = fixture(settings);
  await hidden.behavior.onStartup(async () => false);
  await visible.behavior.onStartup(async () => true);
  const pending = racing.behavior.onStartup(async () => false);
  racing.behavior.onShown(true);
  await pending;
  t.mock.timers.tick(10_000);
  assert.equal(hidden.state.sleeps, 1);
  assert.equal(visible.state.sleeps, 0);
  assert.equal(racing.state.sleeps, 0);
});
