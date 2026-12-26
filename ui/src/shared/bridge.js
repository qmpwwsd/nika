// The page's one door to the shell. What comes back through it is untrusted: a refusal keeps only short words, and an
// event of a wrong shape is dropped.

const WORD = /^[a-z0-9._-]{1,64}$/;

const isObject = (value) => typeof value === 'object' && value !== null && !Array.isArray(value);
/** `value` when it is a short word as a code is, else null. */
export const word = (value) => (typeof value === 'string' && WORD.test(value) ? value : null);

/** A refusal of the shell or the host; its message is its code. */
export class HostError extends Error {
  constructor(code, reason = null, detail = null) {
    super(code);
    this.name = 'HostError';
    this.code = code;
    this.reason = reason;
    this.detail = detail;
  }
}

/** Whether the call was not answered, late or cut off: what was asked for may still have been done. */
export const unanswered = (error) => error?.code === 'unavailable' && ['timeout', 'closed'].includes(error.reason);

/** Whether a save was made and the document that shows it could not be read. */
export const unread = (error) => error?.code === 'unavailable' && error.reason === 'unread';
export const UNREAD_WORDS = 'Saved, but nika could not read the settings back.';

export const BUSY_WORDS = 'nika is busy. Try again in a moment.';

function hostError(raw) {
  const code = word(raw?.code);
  if (code === null) return new HostError('internal');
  return new HostError(code, word(raw.reason), isObject(raw.detail) ? raw.detail : null);
}

/** `{ ev, seq, data }` of a well-formed event, else null. */
function eventOf(payload) {
  if (!isObject(payload)) return null;
  const { ev, seq, data } = payload;
  const fine = typeof ev === 'string' && Number.isSafeInteger(seq) && seq >= 0 && isObject(data);
  return fine ? { ev, seq, data } : null;
}

/** The commands and events of the shell, over Tauri's `invoke` and `listen`. */
export function createBridge({ invoke, listen }) {
  async function send(command, args) {
    try {
      return await invoke(command, args);
    } catch (raw) {
      throw hostError(raw);
    }
  }

  /** Calls `fn` with each page event. Returns the stop; its `ready` settles once the shell listens or refused to. */
  function on(fn) {
    let stopped = false;
    let unlisten = null;
    const handle = (message) => {
      const event = stopped ? null : eventOf(message?.payload);
      if (event === null) return;
      try {
        fn(event);
      } catch (error) {
        globalThis.reportError?.(error);
      }
    };
    const stop = () => {
      stopped = true;
      unlisten?.();
      unlisten = null;
    };
    // `listen` is asked at once; a refusal that it throws ends like a rejected one.
    stop.ready = new Promise((resolve) => resolve(listen('host_event', handle))).then(
      (done) => {
        if (stopped) done();
        else unlisten = done;
      },
      (error) => globalThis.reportError?.(error),
    );
    return stop;
  }

  return {
    call: (op, args = {}) => send('host_call', { op, args }),
    on,
    openLink: (url) => send('open_link', { url }),
    window: (action) => send('window', { action }),
    theme: (name) => send('theme', { theme: name }),
    pickFolder: () => send('pick_folder', {}),
  };
}
