import { defineConfig } from "vite";

export default defineConfig({
  // Tauri expects a fixed port and should fail loudly rather than drift to
  // another one, since tauri.conf.json points at 1420.
  clearScreen: false,
  // The webviews (WebView2, WebKitGTK 2.40+, Safari 16.4+) all run ES2022, so
  // nothing needs down-levelling.
  esbuild: { legalComments: "none" },
  build: {
    target: "es2022",
    modulePreload: { polyfill: false },
    reportCompressedSize: false,
    sourcemap: false,
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/ui/target/**"] },
  },
});
