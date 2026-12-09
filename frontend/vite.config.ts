import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  server: {
    port: 5173,
    proxy: {
      '/api/ws': {
        target: 'http://127.0.0.1:3001',
        ws: true,
      },
      '/api': 'http://127.0.0.1:3001',
    },
  },
});
