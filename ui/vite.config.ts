import path from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const uiRoot = path.resolve(import.meta.dirname);

export default defineConfig(({ mode }) => {
  const formal = mode === "app";
  const previewRoot = path.resolve(uiRoot, "preview");
  return {
    root: formal ? uiRoot : previewRoot,
    plugins: [react()],
    server: {
      host: "127.0.0.1",
      port: formal ? 5174 : 5173,
      strictPort: true,
      fs: {
        allow: [uiRoot],
      },
    },
    build: {
      outDir: path.resolve(uiRoot, formal ? "dist/app" : "dist/preview"),
      emptyOutDir: true,
      rollupOptions: {
        input: formal
          ? {
              main: path.resolve(uiRoot, "index.html"),
              viewer: path.resolve(uiRoot, "viewer.html"),
            }
          : {
              main: path.resolve(previewRoot, "index.html"),
              viewer: path.resolve(previewRoot, "viewer.html"),
            },
      },
    },
  };
});
