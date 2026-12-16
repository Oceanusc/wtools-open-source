import { saveError } from "./saveError.js";
export function createSettingsCollectionQueue({ read, write, apply, report, setBusy }) {
  let items;
  let work = Promise.resolve();
  let pending = 0;
  let queuedRead;

  function enqueue(operation, saving = false) {
    pending++;
    setBusy(true);
    const result = work.then(async () => {
      try {
        items = await operation();
        apply(items);
        return true;
      } catch (error) {
        report(saving ? saveError(error) : error, true);
        return false;
      } finally {
        pending--;
        setBusy(pending > 0);
      }
    });
    work = result.then(() => {});
    return result;
  }

  return {
    load() {
      // Share reads waiting at the tail. An event during a read still needs a fresh snapshot.
      if (!queuedRead) {
        const result = enqueue(() => {
          if (queuedRead === result) queuedRead = undefined;
          return read();
        });
        queuedRead = result;
      }
      return queuedRead;
    },
    mutate(update, message) {
      queuedRead = undefined;
      return enqueue(async () => {
        if (!items) items = await read();
        const next = await write(update(items));
        if (message) report(message);
        return next;
      }, true);
    },
  };
}
