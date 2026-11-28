import { startDragging } from "../host/index.js";

const dragThreshold = 4;

export function useWindowDrag(canStart = () => true) {
  let press = null;
  let dragged = false;

  function pointerdown(event) {
    if (!event.isPrimary || event.button !== 0 || !canStart(event)) return;
    press = { id: event.pointerId, x: event.screenX, y: event.screenY };
    dragged = false;
    event.target.setPointerCapture(event.pointerId);
  }

  function pointermove(event) {
    if (press?.id !== event.pointerId || !(event.buttons & 1)) return;
    if (Math.hypot(event.screenX - press.x, event.screenY - press.y) < dragThreshold) return;

    press = null;
    dragged = true;
    startDragging().catch((error) => console.error("无法拖动 WTools 窗口", error));
  }

  function endPress(event) {
    if (press?.id === event.pointerId) press = null;
  }

  return {
    events: { pointerdown, pointermove, pointerup: endPress, pointercancel: endPress, lostpointercapture: endPress },
    didDrag: () => dragged,
  };
}
