import { ipcMain } from "electron";

ipcMain.handle<string>("notes:read", async (_event, id: string) => {
  return { id, body: "Hello from Electron main" };
});

ipcMain.on("window:minimize", () => {
  // minimize native window
});
