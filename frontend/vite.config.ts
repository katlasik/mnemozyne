/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// In development, `npm run dev` serves the UI with hot reload on :5173 and forwards the API to the
// Rust server (which must be running on :3000). `npm run build` writes frontend/dist, which the
// Rust server serves itself.
export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    // keep the browser's Host header (the string shorthand would rewrite it): the server builds the Google
    // sign-in callback URL from it, so Google sends the player back to :5173
    proxy: { "/api": { target: "http://127.0.0.1:3000", changeOrigin: false } },
  },
  test: {
    environment: "jsdom",
  },
});
