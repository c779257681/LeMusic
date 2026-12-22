import { watch } from "vue";
import type { MainView } from "@lemusic/app-state";
import { useAppStore } from "@lemusic/app-state";
import type { SearchMode, SearchScope, SearchSort } from "@lemusic/core-sdk";

function viewToUrl(
  view: MainView,
  playlistId: string,
  committedQuery: string,
  mode: SearchMode,
  scope: SearchScope,
  sort: SearchSort
): string {
  switch (view) {
    case "recommend":
      return "/";
    case "music_hall":
      return "/music-hall";
    case "library":
      return "/library";
    case "search": {
      const q = committedQuery.trim();
      if (!q) return "/search";
      const qs = new URLSearchParams({ q });
      if (mode === "bili_direct") qs.set("mode", mode);
      if (scope !== "all") qs.set("scope", scope);
      if (sort !== "smart") qs.set("sort", sort);
      return `/search?${qs.toString()}`;
    }
    case "playlist":
      return `/playlist/${encodeURIComponent(playlistId || "system:liked")}`;
    case "recent":
      return "/recent";
    case "import":
      return "/import";
    case "settings":
      return "/settings";
    case "admin":
      return "/admin";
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
        const rawMode = params.get("mode");
        const mode: SearchMode | null =
          rawMode === "music_catalog" || rawMode === "bili_direct" ? rawMode : null;
        const rawScope = params.get("scope");
        const scope: SearchScope =
          rawScope === "music_zone" || rawScope === "all_zones" || rawScope === "local"
            ? rawScope
            : "all";
        const rawSort = params.get("sort");
        const sort: SearchSort =
          rawSort === "play_count" || rawSort === "latest" || rawSort === "favorites"
            ? rawSort
            : "smart";

        store.activeView = "search";
        if (q) {
          const sameState =
            q === store.committedSearchQuery &&
            (mode === null || mode === store.activeSearchMode) &&
            scope === store.searchScope &&
            sort === store.searchSort &&
            store.searchItems.length > 0;
          if (!sameState) {
            await store.runSearch({ query: q, mode, scope, sort, switchView: false });
          }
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
      } else if (path === "/admin") {
        store.activeView = "admin";
      } else {
        store.activeView = "recommend";
      }
    } finally {
      syncingFromLocation = false;
    }
  }

  function pushCurrentRoute() {
    if (syncingFromLocation) return;
    const target = viewToUrl(
      store.activeView,
      store.activePlaylistId,
      store.committedSearchQuery,
      store.activeSearchMode,
      store.searchScope,
      store.searchSort
    );
    const current = window.location.pathname + window.location.search;
    if (target !== current) {
      window.history.pushState({ view: store.activeView }, "", target);
    }
  }

  function onPopState() {
    // Dismiss mobile overlays layer-by-layer on hardware Back press
    if (store.sourcePicker) {
      store.sourcePicker = null;
      pushCurrentRoute();
      return;
    }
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

  // Strictly watch committedSearchQuery (NEVER searchDraft!) so typing never pollutes browser history
  watch(
    () =>
      [
        store.activeView,
        store.activePlaylistId,
        store.committedSearchQuery,
        store.activeSearchMode,
        store.searchScope,
        store.searchSort,
      ] as const,
    () => pushCurrentRoute()
  );

  window.addEventListener("popstate", onPopState);

  return {
    applyLocation,
    back: () => window.history.back(),
    forward: () => window.history.forward(),
    dispose: () => window.removeEventListener("popstate", onPopState),
  };
}
