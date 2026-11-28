const modifierKeys = new Map([
  ["Control", "Ctrl"], ["Alt", "Alt"], ["Shift", "Shift"], ["Meta", "Win"],
]);
const primaryKeys = new Set([
  "Backquote", "Backslash", "BracketLeft", "BracketRight", "Comma", "Equal", "Minus",
  "Period", "Quote", "Semicolon", "Slash", "Backspace", "CapsLock", "Enter", "Space", "Tab",
  "Delete", "End", "Home", "Insert", "PageDown", "PageUp", "PrintScreen", "ScrollLock", "Pause",
  "ArrowDown", "ArrowLeft", "ArrowRight", "ArrowUp", "NumLock", "Escape",
  "NumpadAdd", "NumpadDecimal", "NumpadDivide", "NumpadEnter", "NumpadEqual",
  "NumpadMultiply", "NumpadSubtract", "AudioVolumeDown", "AudioVolumeUp", "AudioVolumeMute",
  "MediaPlay", "MediaPause", "MediaPlayPause", "MediaStop", "MediaTrackNext", "MediaTrackPrevious",
]);

function modifiers(event) {
  return [
    event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift", event.metaKey && "Win",
  ].filter(Boolean);
}

function mainKey(event) {
  const { code, key } = event;
  if (code === "Space" || key === " " || key === "Spacebar" || event.keyCode === 32) return "Space";
  if (/^Key[A-Z]$/.test(code)) return /^[a-z]$/i.test(key) ? key.toUpperCase() : code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (primaryKeys.has(code) || /^(F([1-9]|1\d|2[0-4])|Numpad\d)$/.test(code)) return code;
  return primaryKeys.has(key) ? key : "";
}

export function isShortcutClearKey(key) {
  return /^(Backspace|Delete)$/i.test(key);
}

export function createShortcutRecorder() {
  let down = null;
  let lastTap = null;

  function reset() {
    down = null;
    lastTap = null;
  }

  function keydown(event) {
    const keys = modifiers(event);
    if (event.isComposing || (event.key === "Escape" && !keys.length)
      || (event.key === "Tab" && !event.ctrlKey && !event.altKey && !event.metaKey)) return null;
    if (event.repeat) return {};

    const modifier = modifierKeys.get(event.key);
    if (modifier) {
      if (keys.length === 1) {
        down = { code: event.code, at: event.timeStamp };
      } else {
        reset();
      }
      return { preview: keys.join("+"), error: "" };
    }

    reset();
    const key = mainKey(event);
    if (!key) return { preview: "", error: "无法录制这个键，请试其他按键。" };
    if (!keys.length && isShortcutClearKey(key)) return { preview: "", value: "", error: "" };
    return { preview: "", value: [...keys, key].join("+"), error: "" };
  }

  function keyup(event) {
    const modifier = modifierKeys.get(event.key);
    if (!modifier) return null;
    const press = down;
    down = null;
    const duration = event.timeStamp - press?.at;
    if (press?.code !== event.code || modifiers(event).length || !(duration >= 10 && duration <= 300)) {
      lastTap = null;
      return { preview: "" };
    }
    const delay = event.timeStamp - lastTap?.at;
    if (lastTap?.code === event.code && delay >= 50 && delay < 400) {
      reset();
      return { value: modifier + "+" + modifier, preview: "", error: "" };
    }
    lastTap = { code: event.code, at: event.timeStamp };
    return { preview: "" };
  }

  return { keydown, keyup, reset };
}
