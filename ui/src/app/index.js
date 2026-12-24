import { createBridge } from '../shared/index.js';
import { boot } from './boot.js';

// The page starts only inside the shell, which gives it `window.__TAURI__`. Only this file reads that name.
if (window.__TAURI__) {
  const { core, event } = window.__TAURI__;
  const bridge = createBridge({ invoke: core.invoke, listen: event.listen });
  // Reading the property alone throws where the browser refuses storage; the page then starts without a stored theme.
  let storage = null;
  try {
    storage = window.localStorage;
  } catch {
    // Stays null.
  }
  boot({ bridge, doc: document, win: window, storage });
}
