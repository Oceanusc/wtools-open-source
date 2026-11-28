import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath } from "node:url";

export default defineConfig({
  root: "ui",
  base: "./",
  plugins: [vue()],
  build: {
    outDir: "../ui-dist",
    emptyOutDir: true,
    rollupOptions: {
      input: ["main", "floating-ball", "super-panel", "local-search", "memo-reminder"]
        .map((window) => fileURLToPath(new URL(`./ui/windows/${window}/index.html`, import.meta.url))),
    },
  },
});
