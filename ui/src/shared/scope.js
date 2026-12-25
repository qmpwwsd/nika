// The subscriptions a page makes while it is drawn, so that one that throws half way can end them.

/**
 * `{ ctx, keep(), end() }`: `ctx` whose store, draft and router remember who subscribed. `keep()`, once the page is
 * drawn, forgets them; `end()` takes them away.
 */
export function scoped(ctx) {
  const offs = [];
  let drawing = true;
  const tracked = (source) =>
    source && {
      ...source,
      subscribe(fn) {
        const off = source.subscribe(fn);
        if (drawing) offs.push(off);
        return off;
      },
    };
  return {
    ctx: { ...ctx, store: tracked(ctx.store), draft: tracked(ctx.draft), router: tracked(ctx.router) },
    keep() {
      drawing = false;
      offs.length = 0;
    },
    end() {
      for (const off of offs.splice(0)) off();
    },
  };
}
