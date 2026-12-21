import { createApp } from "vue";
import { createPinia } from "pinia";
import "./style.css";
import { HttpWsTransport, WebShellAdapter } from "@lemusic/core-sdk";
import { configureAppRuntime } from "@lemusic/app-state";
import App from "./App.vue";

configureAppRuntime(new HttpWsTransport(), new WebShellAdapter());

const app = createApp(App);
app.use(createPinia());
app.mount("#app");

if ("serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    navigator.serviceWorker.register("/sw.js").catch(() => {
      // Service Worker registration is optional (e.g. non-HTTPS LAN access)
    });
  });
}
