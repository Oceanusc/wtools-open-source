export function createLauncherKeyboard({
  view, query, context, general, isSettings, menuOpen, licenseDialog, shortcutEditor, settingsCenter,
  actions, clipboard, navigation, toggleMenu, activateSearch, hide, changeView,
}) {
  const { run, togglePin } = actions;
  const { paste, dismissContext } = clipboard;
  const { activeIndex, navigateResults } = navigation;

  return function onKeydown(event) {
    if (event.defaultPrevented || event.isComposing || event.keyCode === 229
      || licenseDialog.value?.open || shortcutEditor.value?.isOpen() || settingsCenter.value?.isModalOpen()) return;
    if (event.key === "Escape") {
      event.preventDefault();
      if (menuOpen.value) { toggleMenu(false); activateSearch(); }
      else if (view.value !== "launch") {
        if (general.value.hideMainWindowOnPluginEsc) hide();
        else if (!isSettings.value || !settingsCenter.value?.navigateBack()) changeView("launch");
      } else if (query.value) query.value = "";
      else if (context.value) dismissContext();
      else hide();
      return;
    }
    if (menuOpen.value || view.value !== "launch"
      || event.target.closest?.("button, select, [role=button]")) return;
    if (event.key === "Tab") {
      event.preventDefault();
      if (general.value.tabKeyFunction === "target-command" && general.value.tabTargetCommand) {
        query.value = general.value.tabTargetCommand;
      } else {
        navigateResults(new KeyboardEvent("keydown", { key: "ArrowDown" }), run);
      }
      return;
    }
    if (event.key === " " && general.value.spaceOpenCommand && !query.value && activeIndex.value >= 0) {
      event.preventDefault();
      run(activeIndex.value);
      return;
    }
    if ((event.ctrlKey && event.key.toLowerCase() === "v") || (event.shiftKey && event.key === "Insert")) {
      event.preventDefault();
      paste();
    } else if (event.ctrlKey && event.key.toLowerCase() === "d") {
      event.preventDefault();
      togglePin(activeIndex.value);
    } else {
      navigateResults(event, run);
    }
  };
}
