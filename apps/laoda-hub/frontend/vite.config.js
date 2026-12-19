import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fileURLToPath } from 'node:url';

export default defineConfig({
  plugins: [svelte()],
  build: { outDir: process.env.LAODA_HUB_FRONTEND_OUT_DIR || 'dist', emptyOutDir: true, rollupOptions: { input: { components: fileURLToPath(new URL('./index.html', import.meta.url)), chat: fileURLToPath(new URL('./chat.html', import.meta.url)), proxy: fileURLToPath(new URL('./proxy.html', import.meta.url)), settings: fileURLToPath(new URL('./settings.html', import.meta.url)), home: fileURLToPath(new URL('./home.html', import.meta.url)), app: fileURLToPath(new URL('./app.html', import.meta.url)) } } },
  server: { proxy: { '/api': 'http://127.0.0.1:8790' } },
});
