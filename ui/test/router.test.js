import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createRouter, parseRoute, ROUTES, routeHref } from '../src/shared/index.js';
import { fakeWindow } from './fake-window.js';

const route = (page, id = null) => ({ page, id, known: true });
const DASHBOARD = route('dashboard');

test('(+) routes and settings ids parse', () => {
  const eight = ['dashboard', 'projects', 'agents', 'workflows', 'activity', 'reports', 'notifications', 'settings'];
  assert.deepEqual(ROUTES, eight);
  for (const page of eight) {
    assert.deepEqual(parseRoute(`#/${page}`), route(page));
    assert.equal(routeHref(page), `#/${page}`);
  }
  assert.deepEqual(parseRoute('#/settings/terminal'), route('settings', 'terminal'));
  assert.deepEqual(parseRoute(`#/settings/${'a'.repeat(64)}`), route('settings', 'a'.repeat(64)));
  assert.equal(routeHref('settings', 'terminal'), '#/settings/terminal');
});

test('(−) an unknown route is the dashboard', () => {
  const bad = ['', '#', '#/x', '#settings', '#/settings/../x', '#/settings/A', `#/settings/${'a'.repeat(65)}`];
  bad.push('#/settings/', '#/settings/a/b', '#/dashboard\n', null, undefined, 3);
  for (const x of bad) assert.deepEqual(parseRoute(x), { page: 'dashboard', id: null, known: false }, String(x));
});

test('(−) an unknown route replaces the address, so Back does not return to it', () => {
  const win = fakeWindow('#/nope');
  const router = createRouter({ win });
  assert.deepEqual(win.replaced, ['#/dashboard']);
  assert.deepEqual(router.current(), DASHBOARD);
  win.open('#/also-nope');
  assert.deepEqual(win.replaced, ['#/dashboard', '#/dashboard']);
});

test('(+) a known address is left alone, and go and a hash change tell the subscribers', () => {
  const win = fakeWindow('#/projects');
  const router = createRouter({ win });
  assert.deepEqual(win.replaced, []);
  const seen = [];
  router.subscribe((next, prev) => seen.push([next.page, prev.page]));
  router.go('#/agents');
  assert.equal(win.location.hash, '#/agents');
  win.open('#/reports');
  router.go('#/reports');
  assert.deepEqual(seen, [
    ['agents', 'projects'],
    ['reports', 'agents'],
  ]);
  router.replace('#/settings/terminal');
  assert.deepEqual(win.replaced, ['#/settings/terminal']);
  assert.deepEqual(router.current(), route('settings', 'terminal'));
  assert.equal(seen.length, 3);
});

test('(−) go and replace never take an address that is no route', () => {
  const win = fakeWindow('#/projects');
  const router = createRouter({ win });
  router.go('https://example.test/');
  assert.equal(win.location.hash, '#/dashboard');
  router.replace('javascript:x');
  assert.deepEqual(win.replaced, ['#/dashboard']);
});

test('(−) a replaceState that throws still sets the route and tells the subscribers', () => {
  const win = fakeWindow('#/projects');
  win.history.replaceState = () => {
    throw new Error('too often');
  };
  const router = createRouter({ win });
  const seen = [];
  router.subscribe((next) => seen.push(next.page));
  router.replace('#/agents');
  assert.deepEqual(router.current(), route('agents'));
  assert.deepEqual(seen, ['agents']);
  // The address is still the old one: going back to it must work.
  router.go('#/projects');
  assert.deepEqual(router.current(), route('projects'));
  assert.equal(createRouter({ win: { ...win, location: { hash: '#/x' } } }).current().page, 'dashboard');
});

test('(−) after stop nothing changes and the listener is gone', () => {
  const win = fakeWindow('#/projects');
  const router = createRouter({ win });
  let calls = 0;
  router.subscribe(() => calls++);
  router.stop();
  assert.equal(win.count('hashchange'), 0);
  router.go('#/agents');
  router.replace('#/agents');
  win.open('#/reports');
  assert.equal(router.current().page, 'projects');
  assert.equal(calls, 0);
  assert.deepEqual(win.replaced, []);
});

test('(−) a subscriber that throws does not stop the others, and a stopped one is left out', () => {
  const router = createRouter({ win: fakeWindow('#/projects') });
  let calls = 0;
  let stopped = 0;
  router.subscribe(() => {
    throw new Error('boom');
  });
  router.subscribe(() => calls++);
  router.subscribe(() => stopped++)();
  router.go('#/agents');
  assert.equal(calls, 1);
  assert.equal(stopped, 0);
});

/** A router on `#/settings` with a guard that answers `answer`, and what it and the subscribers were told. */
function guarded(answer, hash = '#/settings') {
  const win = fakeWindow(hash);
  const router = createRouter({ win });
  const asked = [];
  const seen = [];
  router.subscribe((next) => seen.push(next.page));
  const stop = router.guard((next, prev) => {
    asked.push([next.page, next.id, prev.page]);
    return answer;
  });
  return { win, router, asked, seen, stop };
}

test('(−) a guard that says no keeps the route, whatever asked for it', () => {
  const { win, router, asked, seen } = guarded(false);
  const ways = [() => router.go('#/agents'), () => router.replace('#/settings/terminal'), () => win.open('#/reports')];
  ways.push(
    () => win.open('#/nope'),
    () => router.go('https://example.test/'),
  );
  for (const way of ways) {
    way();
    assert.deepEqual(router.current(), route('settings'));
    assert.equal(win.location.hash, '#/settings');
  }
  assert.equal(asked.length, ways.length);
  assert.deepEqual(seen, []);
  assert.deepEqual(win.replaced, []);
  // Only a typed address or a link had already changed the address.
  assert.deepEqual(win.pushed, ['#/settings', '#/settings']);
});

test('(+) a guard that says yes lets the route change, and is asked once for each', () => {
  const { win, router, asked, seen } = guarded(true);
  router.go('#/agents');
  win.open('#/reports');
  router.replace('#/settings/terminal');
  assert.deepEqual(asked, [
    ['agents', null, 'settings'],
    ['reports', null, 'agents'],
    ['settings', 'terminal', 'reports'],
  ]);
  assert.deepEqual(seen, ['agents', 'reports', 'settings']);
  assert.deepEqual(win.pushed, []);
});

test('(−) the same page and id is not asked about', () => {
  const { win, router, asked } = guarded(false);
  router.go('#/settings');
  router.replace('#/settings');
  win.open('#/settings');
  assert.deepEqual(asked, []);
});

test('(+) go asks once when the hashchange comes later', () => {
  const win = fakeWindow('#/settings');
  const events = [];
  let hash = '#/settings';
  win.location = {
    get hash() {
      return hash;
    },
    set hash(next) {
      hash = next;
      events.push(() => win.emit('hashchange'));
    },
  };
  const router = createRouter({ win });
  let asked = 0;
  router.guard(() => {
    asked++;
    return true;
  });
  router.go('#/agents');
  router.go('#/reports');
  for (const event of events) event();
  assert.equal(asked, 2);
  assert.deepEqual(router.current(), route('reports'));
});

test('(−) an allowed go does not let a later address through unasked', () => {
  const { win, router, asked } = guarded(true);
  router.go('#/agents');
  win.open('#/reports');
  win.open('#/agents');
  assert.equal(asked.length, 3);
});

test('(+) one guard at a time, and an old stop does not take the new one away', () => {
  const { router, asked, stop } = guarded(false);
  const later = [];
  router.guard(() => {
    later.push(1);
    return false;
  });
  stop();
  router.go('#/agents');
  assert.deepEqual([asked.length, later.length], [0, 1]);
  assert.deepEqual(router.current(), route('settings'));
});

test('(+) a stopped guard is not asked, and neither is one of a stopped router', () => {
  const { router, asked, stop } = guarded(false);
  stop();
  router.go('#/agents');
  assert.deepEqual(router.current(), route('agents'));
  assert.deepEqual(asked, []);
  const other = guarded(false);
  other.router.stop();
  other.router.go('#/agents');
  other.win.open('#/reports');
  assert.deepEqual(other.asked, []);
});

test('(−) a go or a replace made while the guard is asked is refused', () => {
  const win = fakeWindow('#/settings');
  const router = createRouter({ win });
  let asked = 0;
  router.guard(() => {
    asked++;
    router.go('#/reports');
    router.replace('#/activity');
    return false;
  });
  router.go('#/agents');
  assert.equal(asked, 1);
  assert.deepEqual(router.current(), route('settings'));
  assert.equal(win.location.hash, '#/settings');
  assert.deepEqual(win.replaced, []);
});

test('(+) after a guard answered, go works again, and also after it threw', () => {
  const reported = globalThis.reportError;
  globalThis.reportError = () => {};
  try {
    const win = fakeWindow('#/settings');
    const router = createRouter({ win });
    router.guard(() => {
      throw new Error('broken');
    });
    router.go('#/agents');
    router.go('#/reports');
    assert.deepEqual(router.current(), route('reports'));
  } finally {
    globalThis.reportError = reported;
  }
});

test('(−) a guard that throws lets the user through, and a pushState that throws keeps the route', () => {
  const reported = [];
  const before = globalThis.reportError;
  globalThis.reportError = (error) => reported.push(error.message);
  try {
    const win = fakeWindow('#/settings');
    const router = createRouter({ win });
    router.guard(() => {
      throw new Error('broken');
    });
    router.go('#/agents');
    assert.deepEqual(router.current(), route('agents'));
    router.guard(() => false);
    win.history.pushState = () => {
      throw new Error('too often');
    };
    win.open('#/reports');
    assert.deepEqual(router.current(), route('agents'));
    assert.deepEqual(reported, ['broken', 'too often']);
  } finally {
    globalThis.reportError = before;
  }
});
