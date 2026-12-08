import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  // relative asset paths: the same build serves from the Flowline server root and from tuandev.app/flowline/
  base: './',
  worker: { format: 'es' },
  server: { port: 5173, proxy: { '/api': { target: 'http://localhost:8080', changeOrigin: true } } },
})
