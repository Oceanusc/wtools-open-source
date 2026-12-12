// One batch per search. Allow a new search to pass one slow, obsolete batch.
export function createHistoryPreviews(load, currentRevision) {
  const waiting = new Set();
  const active = new Set();
  let generation = 0;
  let scheduled = false;

  function drain() {
    scheduled = false;
    if (!waiting.size || active.size >= 2 || [...active].some(job => job.token === generation)) return;
    const batch = [...waiting].slice(0, 8);
    const revision = currentRevision();
    const token = generation;
    const job = { token };
    active.add(job);
    for (const record of batch) waiting.delete(record);

    function finish(results = []) {
      if (!active.delete(job)) return;
      clearTimeout(timer);
      batch.forEach((record, index) => {
        record.pending = false;
        if (token !== generation || revision !== currentRevision()) return;
        const next = results[index];
        if (next?.id === record.id && (record.kind !== "image" || next.image)) Object.assign(record, next);
        else record.failed = true;
      });
      drain();
    }

    const timer = setTimeout(finish, 8000);
    try {
      load({ revision, indices: batch.map((record) => record.index) }).then(finish, () => finish());
    } catch {
      finish();
    }
  }

  function request(record) {
    if (!record.deferred || record.pending) return;
    record.pending = true;
    record.failed = false;
    waiting.add(record);
    if (!scheduled) {
      scheduled = true;
      queueMicrotask(drain);
    }
  }

  function cancel(record) {
    if (waiting.delete(record)) record.pending = false;
  }

  function clear() {
    generation++;
    for (const record of waiting) record.pending = false;
    waiting.clear();
  }

  return { request, cancel, clear };
}
