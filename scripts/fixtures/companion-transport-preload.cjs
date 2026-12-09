'use strict'
const { contextBridge, ipcRenderer } = require('electron')
const subscribe = (channel) => (callback) => {
  const receive = (_, state) => callback(state)
  ipcRenderer.on(channel, receive)
  return () => ipcRenderer.removeListener(channel, receive)
}
contextBridge.exposeInMainWorld('api', {
  miniPlayer: {
    getBootstrap: () => ipcRenderer.invoke('companion-bootstrap'),
    onState: subscribe('companion-state'),
    onSettings: subscribe('companion-settings'),
    onMotionPreference: subscribe('companion-motion'),
    command: (command) => ipcRenderer.send('companion-command', command)
  }
})
