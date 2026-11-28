import { setWindowMaterial, setWindowTheme } from "../host/index.js";

const key = "wtools.appearance";
const materialKey = "wtools.material";
const primaryColorKey = "wtools.primaryColor";
const primaryColors = ["green", "blue", "purple", "orange", "red", "pink"];
const customColorKey = "wtools.customColor";
const darkMedia = window.matchMedia("(prefers-color-scheme: dark)");

function isCurrentlyDark() {
  const theme = document.documentElement.dataset.theme;
  return theme === "dark" || (theme === "system" && darkMedia.matches);
}

export function loadPrimaryColor() {
  try {
    const saved = localStorage.getItem(primaryColorKey);
    if (saved === "custom" || primaryColors.includes(saved)) return saved;
  } catch {
    // Default to green when storage is unavailable.
  }
  return "green";
}

export function loadCustomColor() {
  try {
    const saved = localStorage.getItem(customColorKey);
    if (saved && /^#[0-9a-fA-F]{6}$/.test(saved)) return saved;
  } catch {
    // Default to emerald green.
  }
  return "#059669";
}

export function applyPrimaryColor(choice, save = false, customHex = null) {
  const next = choice === "custom" || primaryColors.includes(choice) ? choice : "green";
  const root = document.documentElement;
  for (const name of primaryColors) root.classList.remove(`theme-${name}`);
  if (next === "custom") {
    const hex = customHex && /^#[0-9a-fA-F]{6}$/.test(customHex) ? customHex : loadCustomColor();
    root.style.setProperty("--primary-color", hex);
    if (save) {
      try { localStorage.setItem(customColorKey, hex); } catch { /* ignore */ }
    }
  } else {
    root.style.removeProperty("--primary-color");
    root.classList.add(`theme-${next}`);
  }
  if (!save) return;
  try { localStorage.setItem(primaryColorKey, next); } catch {
    // The theme color remains in effect for the session.
  }
}

export function loadAppearance() {
  try {
    const saved = localStorage.getItem(key);
    if (saved === "light" || saved === "dark") return saved;
  } catch {
    // Use the system preference if WebView storage is unavailable.
  }
  return "system";
}

export function applyAppearance(choice, save = false) {
  document.documentElement.dataset.theme = choice;
  setWindowTheme(choice === "system" ? null : choice).catch(() => {});
  const material = document.documentElement.dataset.material;
  if (material === "acrylic" || material === "mica") {
    setWindowMaterial(material, isCurrentlyDark()).catch(() => {});
  }
  if (!save) return;
  try { localStorage.setItem(key, choice); } catch {
    // The appearance remains in effect for the session.
  }
}

export function loadMaterial() {
  try {
    const saved = localStorage.getItem(materialKey);
    if (saved === "acrylic" || saved === "mica") return saved;
  } catch {
    // The solid background works without persisted preferences.
  }
  return "none";
}

export function applyMaterial(choice, save = false) {
  const root = document.documentElement;
  const next = choice === "acrylic" || choice === "mica" ? choice : "none";
  root.dataset.material = next;
  setWindowMaterial(next, isCurrentlyDark()).catch(() => {});
  if (!save) return;
  try { localStorage.setItem(materialKey, next); } catch {
    // The material remains in effect for the session.
  }
}
