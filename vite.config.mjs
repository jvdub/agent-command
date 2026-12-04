import { defineConfig } from "vite";

export default defineConfig({
  root: "src/tauri-renderer",
  server: { host: "127.0.0.1", port: 1420, strictPort: true },
  build: { outDir: "../../dist-tauri", emptyOutDir: true },
});
