import { createApp } from "vue";
import LauncherFloatingBall from "../../components/LauncherFloatingBall.vue";
import "../../shared/styles.css";

document.documentElement.classList.add("floating-ball-window");
createApp(LauncherFloatingBall).mount("#app");
