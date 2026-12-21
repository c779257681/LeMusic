import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import tailwindcss from "@tailwindcss/vite";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(rootDir, "../..");
const localPkg = path.resolve(rootDir, "node_modules/vue/package.json");
const fallbackPkg = path.resolve(repoRoot, "apps/desktop-tauri/web-ui/package.json");
const require = createRequire(fs.existsSync(localPkg) ? import.meta.url : fallbackPkg);

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  resolve: {
    alias: {
      "@lemusic/core-sdk": path.resolve(repoRoot, "packages/core-sdk/src/index.ts"),
      "@lemusic/playback-web": path.resolve(repoRoot, "packages/playback-web/src/index.ts"),
      "@lemusic/app-state": path.resolve(repoRoot, "packages/app-state/src/index.ts"),
      "@lemusic/ui-shared/theme.css": path.resolve(repoRoot, "packages/ui-shared/src/styles/theme.css"),
      "@lemusic/ui-shared": path.resolve(repoRoot, "packages/ui-shared/src/index.ts"),
      vue: path.dirname(require.resolve("vue/package.json")),
      pinia: path.dirname(require.resolve("pinia/package.json")),
      "lucide-vue-next": path.dirname(require.resolve("lucide-vue-next/package.json")),
    },
    dedupe: ["vue", "pinia", "lucide-vue-next"],
  },
  server: {
    port: 5174,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8080",
        changeOrigin: true,
        ws: true,
      },
      "/healthz": "http://127.0.0.1:8080",
    },
  },
  build: {
    target: ["es2021", "safari15", "chrome105"],
    minify: "esbuild",
    sourcemap: false,
  },
});
