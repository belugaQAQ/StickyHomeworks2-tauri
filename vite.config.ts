import { mkdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { sentryVitePlugin } from "@sentry/vite-plugin";

// @ts-expect-error process is a nodejs global
const nodeProcess: { platform: string; env: Record<string, string | undefined> } = process;
// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;
const packageJson = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")) as {
  version: string;
};

if (nodeProcess.platform === "win32") {
  const esbuildTempDir = fileURLToPath(new URL("./node_modules/.cache/esbuild-tmp", import.meta.url));
  mkdirSync(esbuildTempDir, { recursive: true });
  nodeProcess.env.TMPDIR = esbuildTempDir;
  nodeProcess.env.TMP = esbuildTempDir;
  nodeProcess.env.TEMP = esbuildTempDir;
}

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [
    vue({
      template: {
        compilerOptions: {
          isCustomElement: (tag) => tag.startsWith("m3e-"),
        },
      },
    }),
    sentryVitePlugin({
      org: "stickyhomeworks2-n",
      project: "sh2n-vue",
      authToken: nodeProcess.env.SENTRY_AUTH_TOKEN,
      disable: !nodeProcess.env.SENTRY_AUTH_TOKEN,
      release: {
        name: `stickyhomeworks2@${packageJson.version}`,
      },
      sourcemaps: {
        filesToDeleteAfterUpload: ["./dist/**/*.map"],
      },
    }),
  ],

  build: {
    sourcemap: "hidden",
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**", "**/.cargo-tmp/**", "**/.tmp-shot/**"],
    },
  },
}));
