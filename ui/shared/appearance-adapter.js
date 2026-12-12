import { onMounted, onUnmounted, ref } from "vue";

let scheme;
let subscribers = 0;

function createColorScheme() {
  const preference = window.matchMedia("(prefers-color-scheme: dark)");
  const root = document.documentElement;
  const read = () => root.dataset.theme === "dark" || (root.dataset.theme === "system" && preference.matches);
  const isDark = ref(read());
  const update = () => { isDark.value = read(); };
  const observer = new MutationObserver(update);
  return {
    isDark,
    start() {
      update();
      observer.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
      preference.addEventListener("change", update);
    },
    stop() {
      observer.disconnect();
      preference.removeEventListener("change", update);
    },
  };
}

export function useColorScheme() {
  scheme ??= createColorScheme();
  onMounted(() => {
    if (++subscribers === 1) scheme.start();
  });
  onUnmounted(() => {
    if (--subscribers === 0) scheme.stop();
  });
  return { isDark: scheme.isDark };
}

const noAdaptation = { isSimpleIcon: false, mainColor: null, isDark: false, needsAdaptation: false };
const cache = new Map();
let cachedChars = 0;
export function releaseIconCache() {
  cache.clear();
  cachedChars = 0;
}

// WebView2 supplies the pixels in place of Electron nativeImage.
export async function analyzeImage(src) {
  if (!src || /^https:/.test(src)) return noAdaptation;
  const hit = cache.get(src);
  if (hit) {
    cache.delete(src);
    cache.set(src, hit);
    return hit;
  }
  const work = decodeIcon(src).catch(() => {
    if (cache.get(src) === work) {
      cache.delete(src);
      cachedChars -= src.length;
    }
    return noAdaptation;
  });
  cache.set(src, work);
  cachedChars += src.length;
  while (cache.size > 256 || cachedChars > 4 * 1024 * 1024) {
    const oldest = cache.keys().next().value;
    cache.delete(oldest);
    cachedChars -= oldest.length;
  }
  return work;
}

async function decodeIcon(src) {
  const image = new Image();
  image.src = src;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = Math.min(40, image.naturalWidth);
  canvas.height = Math.min(40, image.naturalHeight);
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context || !canvas.width || !canvas.height) return noAdaptation;
  context.imageSmoothingEnabled = false;
  context.drawImage(image, 0, 0, canvas.width, canvas.height);
  const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
  const colors = new Map();
  let opaque = 0;
  let main = 0;
  let count = 0;
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] <= 20) continue;
    opaque++;
    const color = data[i] * 65536 + data[i + 1] * 256 + data[i + 2];
    const current = (colors.get(color) || 0) + 1;
    colors.set(color, current);
    if (current > count) { main = color; count = current; }
  }
  let result = noAdaptation;
  if (opaque > 20 && opaque / (data.length / 4) < 0.9) {
    const r = main >> 16;
    const g = (main >> 8) & 255;
    const b = main & 255;
    let similar = 0;
    for (const [color, weight] of colors) {
      const distance = Math.hypot((color >> 16) - r, ((color >> 8) & 255) - g, (color & 255) - b);
      if (distance < 30) similar += weight;
    }
    if (similar / opaque > 0.85) {
      result = {
        isSimpleIcon: true, needsAdaptation: true,
        isDark: (0.299 * r + 0.587 * g + 0.114 * b) < 127.5,
        mainColor: "#" + main.toString(16).padStart(6, "0"),
      };
    }
  }
  return result;
}
