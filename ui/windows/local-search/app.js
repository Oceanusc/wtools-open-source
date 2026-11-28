import { createApp } from "vue";
import LocalSearch from "../../components/LocalSearch.vue";
import { loadAppearance, applyAppearance, loadPrimaryColor, applyPrimaryColor } from "../../shared/theme.js";
import "../../shared/styles.css";

document.documentElement.classList.add("os-windows");
applyAppearance(loadAppearance());
applyPrimaryColor(loadPrimaryColor());
createApp(LocalSearch).mount("#app");
