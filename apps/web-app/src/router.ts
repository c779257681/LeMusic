import { watch } from "vue";
import type { MainView } from "@lemusic/app-state";
import { useAppStore } from "@lemusic/app-state";

function viewToUrl(view: MainView, playlistId: string, searchQuery: string): string {
  switch (view) {
    case "recommend":
      return "/";
    case "music_hall":
      return "/music-hall";
    case "library":
      return "/library";
    case "search":
      return searchQuery.trim()
        ? `/search?q=${encodeURIComponent(searchQuery.trim())}`
        : "/search";
    case "playlist":
      return `/playlist/${encodeURIComponent(playlistId || "system:liked")}`;
    case "recent":
      return "/recent";
    case "import":
      return "/import";
    case "settings":
      return "/settings";
  }
}

export function useWebUrlRouter() {
  const store = useAppStore();
  let syncingFromLocation = false;

  async function applyLocation() {
    syncingFromLocation = true;
    try {
      const path = window.location.pathname;
      const params = new URLSearchParams(window.location.search);

      if (path === "/music-hall") {
        store.activeView = "music_hall";
      } else if (path === "/library") {
        store.activeView = "library";
      } else if (path === "/search") {
        const q = params.get("q") || "";
        store.activeView = "search";
        if (q && q !== store.searchQuery) {
          await store.runSearch(q);
        }
      } else if (path.startsWith("/playlist/")) {
        const id = decodeURIComponent(path.slice("/playlist/".length));
        if (id) {
          await store.openPlaylist(id);
        }
      } else if (path === "/recent") {
        store.activeView = "recent";
      } else if (path === "/import") {
        store.activeView = "import";
        void store.refreshImportJobs();
      } else if (path === "/settings") {
        store.activeView = "settings";
      } else {
        store.activeView = "recommend";
      }
    } finally {
      syncingFromLocation = false;
    }
  }

  function pushCurrentRoute() {
    if (syncingFromLocation) return;
    const target = viewToUrl(store.activeView, store.activePlaylistId, store.searchQuery);
    const current = window.location.pathname + window.location.search;
    if (target !== current) {
      window.history.pushState({ view: store.activeView }, "", target);
    }
  }

  function onPopState() {
    // Dismiss mobile overlays layer-by-layer on hardware Back press
    if (store.actionSheetTrack) {
      store.actionSheetTrack = null;
      pushCurrentRoute();
      return;
    }
    if (store.showDrawer) {
      store.showDrawer = false;
      pushCurrentRoute();
      return;
    }
    if (store.showImmersive) {
      store.showImmersive = false;
      pushCurrentRoute();
      return;
    }
    void applyLocation();
  }

  watch(
    () => [store.activeView, store.activePlaylistId, store.searchQuery] as const,
    () => pushCurrentRoute()
  );

  window.addEventListener("popstate", onPopState);
  void applyLocation();

  return {
    back: () => window.history.back(),
    forward: () => window.history.forward(),
    dispose: () => window.removeEventListener("popstate", onPopState),
  };
}
