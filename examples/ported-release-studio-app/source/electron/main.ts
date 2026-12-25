import { app, ipcMain } from "electron";

ipcMain.handle("studio:open-bundle", async (_event, bundlePath: string) => {
  return { opened: true, bundlePath };
});

ipcMain.handle("studio:sign-artifact", async (_event, releaseId: string) => {
  return { releaseId, signed: true };
});

ipcMain.handle("studio:export-notes", async (_event, version: string) => {
  return { version, exported: true };
});

ipcMain.handle("studio:check-updates", async () => {
  return { available: false };
});

app.whenReady().then(() => {
  console.log("Release Studio desktop shell ready");
});
