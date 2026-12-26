import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("authBridge", {
  login: (email: string, password: string) => ipcRenderer.invoke("auth:login", { email, password }),
  verifyMfa: (code: string) => ipcRenderer.invoke("auth:verify-mfa", code),
  getSession: () => ipcRenderer.invoke("auth:get-session"),
  listDevices: () => ipcRenderer.invoke("auth:list-devices"),
  logout: () => ipcRenderer.invoke("auth:logout"),
  lockVault: () => ipcRenderer.send("auth:lock-vault"),
});
