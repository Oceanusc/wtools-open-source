<script setup>
import { invoke } from "../host/index.js";
import wtoolsMark from "../assets/wtools-mark.svg";
import { useWindowDrag } from "../shared/useWindowDrag.js";

const drag = useWindowDrag();

function openLauncher(event) {
  if (drag.didDrag() && event.detail > 0) return;
  invoke("show_from_floating_ball").catch((error) => console.error("无法打开 WTools", error));
}
function openMenu() {
  invoke("show_floating_ball_menu").catch((error) => console.error("无法打开悬浮球菜单", error));
}
</script>

<template>
  <button class="floating-ball" type="button" title="打开 WTools" aria-label="打开 WTools"
    v-on="drag.events" @click="openLauncher" @contextmenu.prevent="openMenu">
    <img :src="wtoolsMark" width="52" height="52" alt="" draggable="false" />
  </button>
</template>

<style scoped>
:global(html.floating-ball-window) {
  --bg-color: transparent;
}

.floating-ball {
  display: grid;
  place-items: center;
  width: 52px;
  height: 52px;
  margin: 2px;
  padding: 0;
  border-radius: 50%;
  touch-action: none;
  cursor: grab;
}

.floating-ball:hover {
  --ball-brightness: 1.14;
}

.floating-ball:active {
  --ball-brightness: .9;
  cursor: grabbing;
}

.floating-ball:focus-visible {
  outline: 2px solid #c2d9ff;
  outline-offset: -3px;
}

.floating-ball img {
  filter: brightness(var(--ball-brightness, 1)) drop-shadow(0 1px 1px rgb(0 0 0 / 30%));
  pointer-events: none;
}
</style>
