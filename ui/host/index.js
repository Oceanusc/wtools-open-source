// This is the only connection between the ported Vue pages and the Tauri host.
export const invoke = (command, args) => window.__TAURI__.core.invoke(command, args);
export const listen = (event, handler) => window.__TAURI__.event.listen(event, handler);
export const listenWindow = (event, handler) => window.__TAURI__.window.getCurrentWindow().listen(event, handler);
export const isWindowVisible = () => window.__TAURI__.window.getCurrentWindow().isVisible();
export const startDragging = () => window.__TAURI__.window.getCurrentWindow().startDragging();
export const setWindowTheme = (theme) => window.__TAURI__.window.getCurrentWindow().setTheme(theme);

export function setWindowMaterial(material, isDark = false) {
  const currentWindow = window.__TAURI__.window.getCurrentWindow();
  if (material === "mica") {
    return currentWindow.setEffects({ effects: ["mica"] });
  }
  if (material === "acrylic") {
    return currentWindow.setEffects({
      effects: ["acrylic"],
      color: isDark ? [32, 33, 36, 175] : [245, 245, 245, 175],
    });
  }
  return currentWindow.clearEffects();
}
