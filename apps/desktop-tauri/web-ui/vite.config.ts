import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import tailwindcss from "@tailwindcss/vite";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(rootDir, "../../..");
const require = createRequire(import.meta.url);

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
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
  },
  build: {
    target: ["es2021", "chrome105"],
    minify: "esbuild",
    sourcemap: false,
  },
});
