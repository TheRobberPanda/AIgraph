import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import pkg from "./package.json";

export default defineConfig({
  plugins: [react()],
  // Shown bottom-right, so a screenshot says which build it came from.
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  // Tauri expects a fixed port and should fail loudly rather than drift to
  // another one, since tauri.conf.json points at 1420.
  clearScreen: false,
  // The webviews (WebView2, WebKitGTK 2.40+, Safari 16.4+) all run ES2022, so
  // nothing needs down-levelling. Markdown is rendered in the first chat
  // paint, so it stays in the main chunk; only React is split out.
  esbuild: { legalComments: "none" },
  build: {
    target: "es2022",
    cssCodeSplit: true,
    modulePreload: { polyfill: false },
    reportCompressedSize: false,
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (/node_modules[\\/](react|react-dom|scheduler)[\\/]/.test(id)) return "react";
        },
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
