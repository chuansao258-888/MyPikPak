import path from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const uiRoot = path.resolve(import.meta.dirname);

export default defineConfig({
  root: path.resolve(uiRoot, "preview"),
  plugins: [react()],
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
    fs: {
      allow: [uiRoot],
    },
  },
  build: {
    outDir: path.resolve(uiRoot, "dist/preview"),
    emptyOutDir: true,
  },
});
