function behaviorDelay(value) {
  if (value === "immediately") return 0;
  const match = /^(\d+)([sm])$/.exec(value ?? "");
  return match ? Number(match[1]) * (match[2] === "m" ? 60_000 : 1000) : undefined;
}

export function createLauncherBehavior({ getSettings, getView, clearQuery, returnToSearch, releaseCaches }) {
  let hiddenAt = null;
  let clearTimer;
  let sleepTimer;
  let hiddenSession = 0;

  function cancelTimers() {
    clearTimeout(clearTimer);
    clearTimeout(sleepTimer);
  }

  return {
    cancelTimers,
    async onStartup(isVisible) {
      // Starting in the tray never generates a blur event. A focus event
      // during the visibility check always takes precedence over the reply.
      if (!getSettings().mainWindowSleep || hiddenSession !== 0) return;
      if (!await isVisible() && hiddenSession === 0) this.onHidden();
    },
    onHidden() {
      if (hiddenAt !== null) return;
      hiddenAt = Date.now();
      const session = ++hiddenSession;
      const settings = getSettings();
      const delay = behaviorDelay(settings.autoClear);
      if (delay !== undefined) {
        clearTimer = setTimeout(() => {
          if (getView() === "launch") clearQuery();
        }, delay);
      }
      if (settings.mainWindowSleep) {
        sleepTimer = setTimeout(() => releaseCaches(() => hiddenAt !== null && session === hiddenSession),
          settings.mainWindowSleepSeconds * 1000);
      }
    },
    onShown(wasHidden) {
      cancelTimers();
      const delay = behaviorDelay(getSettings().autoBackToSearch);
      const elapsed = hiddenAt === null ? 0 : Date.now() - hiddenAt;
      hiddenAt = null;
      hiddenSession++;
      if (wasHidden && getView() !== "launch" && delay !== undefined && elapsed >= delay) {
        returnToSearch();
      }
    },
    dispose() {
      cancelTimers();
      hiddenAt = null;
      hiddenSession++;
    },
  };
}
