import { createApp } from "vue";
import { createPinia } from "pinia";
import "./style.css";
import App from "./App.vue";
import DesktopLyricWindow from "./components/DesktopLyricWindow.vue";

const params = new URLSearchParams(window.location.search);
const isDesktopLyric = params.get("window") === "desktop-lyric";

const app = createApp(isDesktopLyric ? DesktopLyricWindow : App);
app.use(createPinia());
app.mount("#app");
