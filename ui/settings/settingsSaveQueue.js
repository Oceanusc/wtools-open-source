import { saveError } from "./saveError.js";
// Serialize host operations and merge writes that have not started yet.
export function createSettingsSaveQueue({ save, apply, setBusy, report, reload }) {
  const pending = [];
  let work = null;

  function start() {
    if (work) return work;
    setBusy(true);
    work = Promise.resolve().then(async () => {
      try {
        let snapshot;
        while (pending.length) {
          const job = pending.shift();
          try {
            const result = await (job.operation ? job.operation() : save(job.config));
            if (result != null) snapshot = result;
          } catch (error) {
            report(saveError(error), true);
            snapshot = undefined;
            if (!pending.length) {
              try { snapshot = await reload(); }
              catch (reloadError) { report(reloadError, true); }
            }
          }
          if (!pending.length && snapshot != null) {
            apply(snapshot);
            snapshot = undefined;
          }
        }
      } finally {
        work = null;
        setBusy(false);
      }
    });
    return work;
  }

  return {
    save(config) {
      const last = pending.at(-1);
      if (last && !last.operation) last.config = { ...last.config, ...config };
      else pending.push({ config: { ...config } });
      return start();
    },
    run(operation) {
      pending.push({ operation });
      return start();
    },
  };
}
