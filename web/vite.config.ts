import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, type ProxyOptions } from "vite";

const target = process.env.AKAITO_DEV_SERVER ?? "http://localhost:3210";

// The server accepts only its own origin. Translate requests made by the page
// this dev server serves, and leave any other origin for the server to reject.
const proxy: ProxyOptions = {
  target,
  changeOrigin: true,
  configure: (server) => {
    server.on("proxyReq", (request, incoming) => {
      if (incoming.headers.origin === `http://${incoming.headers.host}`)
        request.setHeader("origin", new URL(target).origin);
    });
  },
};

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
    proxy: { "/api": proxy, "/auth": proxy },
  },
});
