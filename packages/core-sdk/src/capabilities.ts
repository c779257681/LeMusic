import type { LanServerStatus } from "./types";

export type HostKind = "desktop-tauri" | "web-pc" | "web-mobile" | "web-pwa";

export interface ShellCapabilities {
  readonly hostKind: HostKind;
  readonly hasCustomWindowControls: boolean;
  readonly hasDesktopLyricWindow: boolean;
  readonly hasDocumentPipLyric: boolean;
  readonly hasLocalWasapiDevices: boolean;
  readonly supportsLanServerHost: boolean;
  readonly supportsCloudSync?: boolean;
  supportsRemoteDesktopMode: boolean;
  readonly supportsInstallPwa: boolean;
}

export interface ShellAdapter {
  readonly capabilities: ShellCapabilities;
  openExternalUrl(url: string): Promise<void>;
  minimizeWindow?(): Promise<void>;
  toggleMaximizeWindow?(): Promise<void>;
  closeWindow?(): Promise<void>;
  toggleDesktopLyric?(): Promise<boolean>;
  setLyricClickThrough?(locked: boolean): Promise<void>;
  getLanServerStatus?(): Promise<LanServerStatus>;
  startLanServer?(port?: number, password?: string | null): Promise<LanServerStatus>;
  stopLanServer?(): Promise<LanServerStatus>;
  togglePipLyric?(getText: () => { title: string; artist: string; line: string }): Promise<boolean>;
}
