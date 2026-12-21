import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// In development the Vite server proxies /api to the local daemon. The
// daemon rejects non-loopback Host headers, so changeOrigin rewrites Host.
export default defineConfig({
  plugins: [react()],
  server: {
    host: "127.0.0.1",
    port: 5173,
    proxy: { "/api": { target: "http://127.0.0.1:7878", changeOrigin: true } },
  },
  build: { outDir: "dist", sourcemap: false },
  test: { environment: "node" },
} as any);
