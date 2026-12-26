import { ipcMain } from "electron";

ipcMain.handle("auth:login", async (_event, payload: { email: string; password: string }) => {
  return { ok: true, user: payload.email, mfaRequired: true };
});

ipcMain.handle("auth:verify-mfa", async (_event, code: string) => {
  return { verified: code.length === 6 };
});

ipcMain.handle("auth:get-session", async () => {
  return { active: true, expiresInSec: 3600 };
});

ipcMain.handle("auth:list-devices", async () => {
  return [{ id: "win-11-workstation", trusted: true }];
});

ipcMain.handle("auth:logout", async () => {
  return { cleared: true };
});

ipcMain.on("auth:lock-vault", () => {
  console.log("Vault locked");
});
