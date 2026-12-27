const chrome = globalThis.browser || globalThis.chrome
import './bridge.mjs'
import { archive, reopen } from './sessions.mjs'

// Keep operations alive even after the action popup loses focus.
chrome.runtime.onMessage.addListener((msg, sender, respond) => {
  if (sender.id !== chrome.runtime.id || sender.url?.split('#')[0] !== chrome.runtime.getURL('index.html')) return
  navigator.locks.request('windowSessions', {ifAvailable: true}, async lock => {
    if (!lock) throw Error('其他視窗正在操作，請稍後再試')
    if (msg.action === 'archive' && Array.isArray(msg.targets))
      return archive(chrome, msg.targets, msg.lastId)
    if (msg.action === 'reopen') return reopen(chrome, msg.id, msg.win, msg.tab, msg.alternate)
    throw Error('未知操作')
  }).then(result => respond({result}), err => respond({error: err.message}))
  return true
})
