import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

const apiTarget = process.env.HALCYON_API_TARGET ?? 'http://127.0.0.1:8080';
const isLocalTarget = /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?(\/|$)/.test(apiTarget);

export default defineConfig({
  plugins: [tailwindcss(), sveltekit()],
  server: {
    proxy: {
      '/api': { target: apiTarget, changeOrigin: !isLocalTarget, ws: true } // ws: server console
    }
  }
});
