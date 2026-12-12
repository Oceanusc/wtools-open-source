// Coalesce visibility notifications into one bounded host request at a time.
export function createHistoryPreviews(load, currentRevision) {
  const waiting = new Set();
  let running = false;
  let generation = 0;

  async function drain() {
    while (waiting.size) {
      const batch = [...waiting].slice(0, 8);
      const revision = currentRevision();
      const token = generation;
      for (const record of batch) waiting.delete(record);
      try {
        const results = await load({ revision, indices: batch.map((record) => record.index) });
        if (token !== generation || revision !== currentRevision()) continue;
        batch.forEach((record, index) => {
          const next = results[index];
          if (next?.id === record.id && (record.kind !== "image" || next.image)) Object.assign(record, next);
          else record.failed = true;
        });
      } catch {
        if (token === generation && revision === currentRevision()) {
          for (const record of batch) record.failed = true;
        }
      } finally {
        for (const record of batch) record.pending = false;
      }
    }
    running = false;
  }

  function request(record) {
    if (!record.deferred || record.pending) return;
    record.pending = true;
    record.failed = false;
    waiting.add(record);
    if (!running) {
      running = true;
      queueMicrotask(drain);
    }
  }

  function clear() {
    generation++;
    for (const record of waiting) record.pending = false;
    waiting.clear();
  }

  return { request, clear };
}
