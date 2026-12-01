import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

// The page must be cross-origin isolated: the simulator will share memory
// with a worker, and browsers only allow that under these two headers.
// They are set from the start so nothing is ever added that breaks them.
const isolation = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
};

export default defineConfig({
  plugins: [vue()],
  // One `.env`, at the repository's root, for the page and the command line.
  envDir: "..",
  // The simulator's worker is a module, as the page is.
  worker: { format: "es" },
  server: { headers: isolation },
  preview: { headers: isolation },
});
