import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("releaseStudio", {
  openBundle: (bundlePath: string) => ipcRenderer.invoke("studio:open-bundle", bundlePath),
  signArtifact: (releaseId: string) => ipcRenderer.invoke("studio:sign-artifact", releaseId),
  exportNotes: (version: string) => ipcRenderer.invoke("studio:export-notes", version),
  checkUpdates: () => ipcRenderer.invoke("studio:check-updates"),
});
