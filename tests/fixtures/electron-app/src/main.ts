import { ipcMain } from 'electron';

const helpText = `ipcMain.handle('fake:open', () => {})
/* fake comment
ipcMain.handle('fake:multiline', () => {})
`;

ipcMain.handle('files:read', async (_event, filePath: string) => {
  return filePath;
});

ipcMain.on('app:quit', () => {
  // shutdown hook
});
