import { ipcRenderer } from "electron";

export const readNote = (id: string) => ipcRenderer.invoke<string>("notes:read", id);
export const minimize = () => ipcRenderer.send("window:minimize");
export const getVersion = () => ipcRenderer.invoke("app:getVersion");
