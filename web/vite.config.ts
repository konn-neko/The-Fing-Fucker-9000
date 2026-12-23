import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// During development `npm run dev` proxies API and WebSocket traffic to a local
// agent (`lantern serve` on port 9000). Production builds are embedded into the
// Rust binary and served from the same origin, so no proxy is needed there.
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2020',
    chunkSizeWarningLimit: 1200,
  },
  server: {
    port: 5173,
    proxy: {
      '/api': { target: 'http://127.0.0.1:9000', changeOrigin: false, ws: true },
      '/relay': { target: 'http://127.0.0.1:9000', changeOrigin: false, ws: true },
    },
  },
});
