// Run from the extension folder with node --test tests/protocol.test.mjs.
// The browser, native host, HTTP endpoint and clock are all stand-ins.
// No downloads or operating-system integrations are started.
import test, { mock } from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = process.env.SDM_EXTENSION_SRC || path.resolve(here, '../src');
const protocolUrl = pathToFileURL(path.join(src, 'protocol.js')).href;

let native = async () => { throw new Error('no fake native host set'); };
let stored = {};
globalThis.chrome = {
  runtime: { sendNativeMessage: (host, msg) => native(host, msg), getURL: () => 'chrome-extension://fake/' },
  storage: {
    local: { get: async () => stored, set: async () => {} },
    session: { get: async () => ({}), set: async () => {} },
    onChanged: { addListener() {} }
  }
};

let fresh = 0;
const load = () => import(`${protocolUrl}?case=${++fresh}`);

function batch(n) {
  return Array.from({ length: n }, (_, i) => ({ type: 'http', link: `https://files.example.test/${i}.zip` }));
}

// Each copy of a request that reaches the app, by route. `hostFails` makes the browser
// report a native messaging error that is neither "host missing" nor a timeout.
function recorder({ hostReplyMs = 0, hostAnswer = { ok: true, result: { ok: true, ids: [] } }, hostMissing = false, hostFails = false, httpReplyMs = 0 } = {}) {
  const got = [];
  let reached;
  const hostHasIt = new Promise((resolve) => (reached = resolve));
  native = (host, msg) => {
    if (msg.action === 'config') return Promise.resolve({ ok: true, result: { port: 15161, apiKey: 'synthetic-key' } });
    if (hostMissing) return Promise.reject(new Error('Specified native messaging host not found.'));
    if (hostFails) return Promise.reject(new Error('Failed to start native messaging host.'));
    const items = msg.payload.items ? msg.payload.items.map((x) => x.link) : [msg.payload.url];
    got.push({ via: 'native', action: msg.action, items });
    reached();
    return new Promise((resolve) => setTimeout(() => resolve(hostAnswer), hostReplyMs));
  };
  globalThis.fetch = (url, init) => {
    const body = JSON.parse(init.body);
    got.push({ via: 'http', path: new URL(url).pathname, items: body.items ? body.items.map((x) => x.link) : [body.url] });
    reached();
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => resolve({ status: 200, ok: true, json: async () => ({ ok: true, ids: [] }) }), httpReplyMs);
      init.signal?.addEventListener('abort', () => {
        clearTimeout(timer);
        const error = new Error('aborted');
        error.name = 'AbortError';
        reject(error);
      });
    });
  };
  return { got, hostHasIt };
}

const via = (got) => got.map((g) => `${g.via}:${g.items.length}`);

// ---- the hub's checks --------------------------------------------------------------------

test('a batch the host refuses is not sent again over HTTP', async () => {
  const { add } = await load();
  const { got } = recorder({ hostAnswer: { ok: false, error: 'the items list is empty' } });
  const reply = await add(batch(500), { silentAdd: false });
  assert.equal(reply.ok, false);
  assert.equal(reply.kind, 'refused');
  assert.deepEqual(got.map((g) => g.via), ['native']);
});

test('with a manual port and key each batch goes over HTTP exactly once, the next one too', async () => {
  const { add } = await load();
  stored = { options: { manualPort: 15161, manualKey: 'synthetic-key' } };
  try {
    const { got } = recorder({ hostMissing: true });
    assert.equal((await add(batch(500), { silentAdd: false })).ok, true);
    assert.equal((await add(batch(3), { silentAdd: false })).ok, true);
    assert.deepEqual(got.map((g) => [g.via, g.items.length]), [['http', 500], ['http', 3]]);
  } finally {
    stored = {};
  }
});

test('with no native host and no manual port the batch is refused once, never half sent', async () => {
  const { add } = await load();
  const { got } = recorder({ hostMissing: true });
  const reply = await add(batch(500), { silentAdd: false });
  assert.equal(reply.ok, false);
  assert.equal(reply.kind, 'no-host');
  assert.deepEqual(got, []);
});

test('a host that answers in time delivers the batch once', async () => {
  const { add } = await load();
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const { got, hostHasIt } = recorder({ hostReplyMs: 11_000 });
    const pending = add(batch(500), { silentAdd: false });
    await hostHasIt;
    mock.timers.tick(11_000);
    assert.equal((await pending).ok, true);
    assert.deepEqual(got.map((g) => g.via), ['native']);
  } finally {
    mock.timers.reset();
  }
});

// ---- the counterexamples, now checks ----------------------------------------------------

test('a host that answers after 12 s is waited for, not sent the batch again', async () => {
  const { add } = await load();
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const { got, hostHasIt } = recorder({ hostReplyMs: 13_000 });
    const pending = add(batch(500), { silentAdd: false });
    await hostHasIt;
    mock.timers.tick(12_000); // the old WAKE_MS: nothing may happen here
    mock.timers.tick(1_000); // the host's late reply
    const reply = await pending;
    assert.deepEqual(reply, { ok: true, via: 'native' });
    assert.deepEqual(via(got), ['native:500'], 'the same 500 links reached the app twice');
  } finally {
    mock.timers.reset();
  }
});

test('a late host never leaves one captured file with both the browser and the app', async () => {
  const { add } = await load();
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const { got, hostHasIt } = recorder({ hostReplyMs: 13_000 });
    globalThis.fetch = async () => { throw new TypeError('fetch failed'); };
    const pending = add(batch(1), { silentAdd: false });
    await hostHasIt;
    mock.timers.tick(13_000);
    const reply = await pending;
    // background.js: ok -> the browser drops its copy; the app has the one copy.
    assert.equal(reply.ok, true);
    assert.deepEqual(via(got), ['native:1']);
  } finally {
    mock.timers.reset();
  }
});

// ---- what the fix itself must keep -------------------------------------------------------

test('a handoff the host confirms late is waited for, not handed over again', async () => {
  const { handoff } = await load();
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const { got, hostHasIt } = recorder({ hostReplyMs: 14_000 });
    const pending = handoff({ url: 'https://files.example.test/done.zip' });
    await hostHasIt;
    mock.timers.tick(14_000);
    assert.deepEqual(await pending, { ok: true, via: 'native' });
    assert.deepEqual(via(got), ['native:1']);
  } finally {
    mock.timers.reset();
  }
});

test('a host past its own limits is reported unconfirmed, not sent over HTTP', async () => {
  const { add } = await load();
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const { got, hostHasIt } = recorder({ hostReplyMs: 120_000 });
    const pending = add(batch(5), { silentAdd: false });
    await hostHasIt;
    mock.timers.tick(60_000);
    const reply = await pending;
    assert.equal(reply.ok, false, 'the browser keeps its download');
    assert.equal(reply.kind, 'slow');
    assert.match(reply.error, /may still arrive/);
    assert.deepEqual(via(got), ['native:5']);
  } finally {
    mock.timers.reset();
  }
});

test('an HTTP add the app answers after 2 s counts once and is not failed early', async () => {
  const { add } = await load();
  stored = { options: { manualPort: 15161, manualKey: 'synthetic-key' } };
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const { got, hostHasIt } = recorder({ hostMissing: true, httpReplyMs: 5_000 });
    const pending = add(batch(500), { silentAdd: true });
    await hostHasIt;
    mock.timers.tick(5_000);
    assert.deepEqual(await pending, { ok: true, via: 'http' });
    assert.deepEqual(via(got), ['http:500']);
  } finally {
    mock.timers.reset();
    stored = {};
  }
});

test('an HTTP add the app took but never answered is unconfirmed, sent once', async () => {
  const { add } = await load();
  stored = { options: { manualPort: 15161, manualKey: 'synthetic-key' } };
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const { got, hostHasIt } = recorder({ hostMissing: true, httpReplyMs: 90_000 });
    const pending = add(batch(2), { silentAdd: false });
    await hostHasIt;
    mock.timers.tick(30_000);
    const reply = await pending;
    assert.equal(reply.ok, false);
    assert.equal(reply.kind, 'slow');
    assert.deepEqual(via(got), ['http:2']);
  } finally {
    mock.timers.reset();
    stored = {};
  }
});

test('a host the browser could not reach still gets the batch to the app once, over HTTP', async () => {
  const { add } = await load();
  const { got } = recorder({ hostFails: true });
  const reply = await add(batch(3), { silentAdd: false });
  assert.deepEqual(reply, { ok: true, via: 'http' });
  assert.deepEqual(via(got), ['http:3']);
});

test('a refused HTTP add is final', async () => {
  const { add } = await load();
  stored = { options: { manualPort: 15161, manualKey: 'synthetic-key' } };
  try {
    const got = [];
    native = () => Promise.reject(new Error('Specified native messaging host not found.'));
    globalThis.fetch = async (url, init) => {
      got.push(JSON.parse(init.body).items.length);
      return { status: 400, ok: false, json: async () => ({ ok: false, error: 'no valid links' }) };
    };
    const reply = await add(batch(4), { silentAdd: false });
    assert.equal(reply.kind, 'refused');
    assert.equal(reply.error, 'no valid links');
    assert.deepEqual(got, [4]);
  } finally {
    stored = {};
  }
});
for (const errorText of ['Native host has exited.', 'Error when communicating with the native messaging host.']) {
  test('no second delivery on an ambiguous reply: ' + errorText, async () => {
    const { add } = await load();
    const deliveries = [];
    native = async (_host, message) => {
      if (message.action === 'config') return {ok:true,result:{port:15161,apiKey:'fixture'}};
      deliveries.push('native');
      throw new Error(errorText);
    };
    globalThis.fetch = async () => {
      deliveries.push('http');
      return {status:200,ok:true,json:async()=>({ok:true})};
    };
    const reply = await add(batch(2), {silentAdd:false});
    assert.deepEqual(deliveries, ['native']);
    assert.equal(reply.ok,false);
    assert.match(reply.error,/confirm|check Seamless/i);
  });
}

test('a missing host can use a known application connection once', async () => {
  const { add } = await load();
  const { got } = recorder({ hostMissing: true });
  const session = chrome.storage.session;
  chrome.storage.session = {get:async()=>({conn:{port:15161,apiKey:"fixture"}}),set:async()=>{}};
  try {
    const reply = await add(batch(5), {silentAdd:false});
    assert.deepEqual(reply, {ok:true,via:"http"});
    assert.deepEqual(via(got), ["http:5"]);
  } finally {
    chrome.storage.session = session;
  }
});

test('a late refusal is final even when the host spent time starting', async () => {
  const { add } = await load();
  mock.timers.enable({apis:["setTimeout"]});
  try {
    const {got,hostHasIt} = recorder({ hostReplyMs:23_000, hostAnswer:{ok:false,error:"declined"} });
    const pending=add(batch(5), {silentAdd:false});
    await hostHasIt;
    mock.timers.tick(12_000);
    await new Promise(resolve=>setImmediate(resolve));
    mock.timers.tick(11_000);
    const reply=await pending;
    assert.equal(reply.kind,"refused");
    assert.deepEqual(via(got), ["native:5"]);
  } finally {
    mock.timers.reset();
  }
});
