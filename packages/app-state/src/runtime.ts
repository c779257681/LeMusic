import type { CoreTransport, ShellAdapter } from "@lemusic/core-sdk";

let activeTransport: CoreTransport | null = null;
let activeShell: ShellAdapter | null = null;

export function configureAppRuntime(transport: CoreTransport, shell: ShellAdapter) {
  activeTransport = transport;
  activeShell = shell;
}

export function getTransport(): CoreTransport {
  if (!activeTransport) {
    throw new Error("LeMusic runtime not initialized: call configureAppRuntime() before mounting");
  }
  return activeTransport;
}

export function getShell(): ShellAdapter {
  if (!activeShell) {
    throw new Error("LeMusic shell not initialized: call configureAppRuntime() before mounting");
  }
  return activeShell;
}
