// @ts-check
/** @typedef {import("../host/settings").AppearanceSnapshot} AppearanceSnapshot */
// The save queue only applies its last snapshot. Keep image changes from earlier jobs.
export function createAppearanceReader() {
  /** @type {{wallpaperDataUrl: string | null, avatarDataUrl: string | null}} */
  let images = { wallpaperDataUrl: null, avatarDataUrl: null };
  /** @param {Promise<AppearanceSnapshot | null>} operation */
  return async (operation) => {
    const snapshot = await operation;
    if (snapshot == null) return null;
    const merged = { ...images, ...snapshot };
    images = { wallpaperDataUrl: merged.wallpaperDataUrl ?? null, avatarDataUrl: merged.avatarDataUrl ?? null };
    return merged;
  };
}
