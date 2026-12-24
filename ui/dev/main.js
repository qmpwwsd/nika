// The page over the fake host: what the preview and the fake window run. The paths from the root exist only when the
// page is served.
import { boot } from '/app/boot.js';
import { createBridge, h } from '/shared/index.js';
import { createFakeHost, SCENARIOS } from './fake-host.js';
import { FIXTURES } from './fixtures.gen.js';

const asked = new URLSearchParams(window.location.search).get('scenario');
const scenario = SCENARIOS.includes(asked) ? asked : 'busy';
const ops = JSON.parse(FIXTURES['ops.json']);
const host = createFakeHost({ fixtures: FIXTURES, ops, scenario, awaits: true });

const options = SCENARIOS.map((name) => h('option', { value: name, text: name, selected: name === scenario }));
const select = h('select', { onchange: () => host.scenario(select.value) }, options);
const fake = { label: 'Fake data', controls: h('label', null, 'Scenario ', select) };

// A store in memory: the preview writes nothing to the browser.
const kept = new Map();
const storage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) };

boot({ bridge: createBridge(host), doc: document, win: window, storage, fake });
