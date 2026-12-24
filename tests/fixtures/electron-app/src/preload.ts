import { contextBridge, ipcRenderer } from 'electron';

contextBridge.exposeInMainWorld('desktopApi', {
  readFile: (path: string) => ipcRenderer.invoke('files:read', path),
  quit: () => ipcRenderer.send('app:quit'),
  version: () => ipcRenderer.invoke('app:version'),
});
