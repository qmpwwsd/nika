import { renderSettings } from './frame.js';

// It follows its section itself, so the frame draws it once for all of them.
export const page = { title: 'Settings', icon: 'settings', ownsId: true, render: renderSettings };
