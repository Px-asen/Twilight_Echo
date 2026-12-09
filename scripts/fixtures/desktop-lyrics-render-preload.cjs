'use strict'
const { contextBridge, ipcRenderer } = require('electron')
const noop = () => {}
const subscribe = () => noop
contextBridge.exposeInMainWorld('api', {
  desktopLyrics: {
    bootstrap: () => ipcRenderer.invoke('lyric-render-bootstrap'),
    updateQuickSettings: (patch) => ipcRenderer.invoke('lyric-render-patch', patch),
    setLocked: (locked) => ipcRenderer.invoke('lyric-render-patch', { locked }),
    setInteractionActive: async () => {},
    setPausedHidden: async () => {},
    onSessionChanged: subscribe,
    onClockChanged: subscribe,
    onSettingsChanged: subscribe,
    onFreezeClock: subscribe,
    onHoverIntent: subscribe,
    ready: noop,
    transport: noop,
    close: noop,
    moveTo: noop,
    moveEnd: noop
  }
})
