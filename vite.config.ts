import { defineConfig } from "vite";

export default defineConfig({
  // Tauri expects a fixed port and should fail loudly rather than drift to
  // another one, since tauri.conf.json points at 1420.
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/ui/target/**"] },
  },
});
