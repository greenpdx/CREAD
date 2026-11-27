import { createApp } from "vue";

import App from "./App.vue";
import init from "../pkg/creda_web.js";

// The WebAssembly module has to be loaded before anything draws.
await init();
createApp(App).mount("#app");
