import { h, setChildren } from '../shared/index.js';

// The page starts only inside the shell, which gives it `window.__TAURI__`. Only this file reads that name.
if (window.__TAURI__) setChildren(document.getElementById('app'), h('h1', { text: 'nika' }));
