import { createApp } from "vue";
import { createPinia } from "pinia";
import "./style.css";
import { configureAppRuntime } from "@lemusic/app-state";
import { TauriShellAdapter, TauriTransport } from "./tauriAdapter";
import App from "./App.vue";
import DesktopLyricWindow from "./components/DesktopLyricWindow.vue";

configureAppRuntime(new TauriTransport(), new TauriShellAdapter());

const params = new URLSearchParams(window.location.search);
const isDesktopLyric = params.get("window") === "desktop-lyric";

const app = createApp(isDesktopLyric ? DesktopLyricWindow : App);
app.use(createPinia());
app.mount("#app");
