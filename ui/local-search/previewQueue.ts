export function createPreviewQueue<T>(load: (path: string) => Promise<T>, delay = 120) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let revision = 0;
  let running = 0;
  let pending: (() => void) | undefined;

  function cancel() {
    revision++;
    clearTimeout(timer);
    pending = undefined;
  }

  function schedule(path: string, onResult: (value: T) => void, onError: (error: unknown) => void) {
    cancel();
    const token = revision;
    function run() {
      pending = undefined;
      running++;
      // Each started read owns its deadline, even after the selection changes.
      let done = false;
      function finish(deliver: () => void) {
        if (done) return;
        done = true;
        clearTimeout(deadline);
        running--;
        drain();
        if (token === revision) deliver();
      }
      const deadline = setTimeout(() => finish(() => onError("文件预览超时，请稍后重试。")), 8000);
      try {
        load(path).then(
          (value) => finish(() => onResult(value)),
          (error) => finish(() => onError(error)),
        );
      } catch (error) {
        finish(() => onError(error));
      }
    }
    timer = setTimeout(() => {
      pending = run;
      drain();
    }, delay);
  }

  function drain() {
    if (running < 2) pending?.();
  }

  return { schedule, cancel };
}
