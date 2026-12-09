'use strict'
const { contextBridge, ipcRenderer } = require('electron')
const subscribe = () => () => {}
contextBridge.exposeInMainWorld('api', {
  trayPlayer: {
    getBootstrap: () => ipcRenderer.invoke('companion-bootstrap'),
    onState: subscribe,
    onMotionPreference: subscribe,
    command: (command) => ipcRenderer.send('companion-command', command),
    navigate: (target) => ipcRenderer.send('companion-command', { navigate: target }),
    hide: () => ipcRenderer.send('companion-command', { hide: true })
  }
})
