import { createApp } from "vue";
import App from "./App.vue";
import { loadAppearance, applyAppearance, loadMaterial, applyMaterial, loadPrimaryColor, applyPrimaryColor } from "../../shared/theme.js";
import "../../shared/styles.css";

document.documentElement.classList.add("os-windows");
applyAppearance(loadAppearance());
applyPrimaryColor(loadPrimaryColor());
applyMaterial(loadMaterial());
createApp(App).mount("#app");
