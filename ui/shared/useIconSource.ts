import { onScopeDispose, shallowRef } from "vue";
import type { IconSource } from "./ztools-types";

export function useIconSource() {
  const scale = shallowRef(window.devicePixelRatio);
  let resolution: MediaQueryList;

  function observeScale() {
    resolution?.removeEventListener("change", observeScale);
    scale.value = window.devicePixelRatio;
    resolution = window.matchMedia("(resolution: " + scale.value + "dppx)");
    resolution.addEventListener("change", observeScale);
  }

  observeScale();
  onScopeDispose(() => resolution.removeEventListener("change", observeScale));

  return (item: { icon?: string | null; iconSources?: IconSource[] | null }, size: number) => {
    const sources = item.iconSources;
    const pixels = Math.round(size * scale.value);
    return sources?.find(({ width }) => width >= pixels)?.url ?? sources?.at(-1)?.url ?? item.icon;
  };
}
