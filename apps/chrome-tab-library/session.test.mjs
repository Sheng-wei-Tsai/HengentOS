import assert from 'node:assert/strict';
import test from 'node:test';
import { archive, history } from './sessions.mjs';

const windows = [
  { id: 11, tabs: [
    { title: 'Docs', url: 'https://example.org/docs', index: 0, pinned: true, active: false },
    { title: 'Notes', url: 'https://example.org/notes', index: 1, pinned: false, active: true },
  ] },
  { id: 22, tabs: [
    { title: 'Inbox', url: 'https://example.com/', index: 0, pinned: false, active: true },
  ] },
];

function fakeChrome({ writeError } = {}) {
  const open = structuredClone(windows);
  const stored = {};
  const events = [];
  const api = {
    windows: {
      async getAll(options) {
        assert.deepEqual(options, { populate: true });
        return structuredClone(open);
      },
      async remove(id) {
        events.push(id);
        const index = open.findIndex(win => win.id === id);
        assert.notEqual(index, -1);
        open.splice(index, 1);
      },
    },
    storage: {
      local: {
        async get(key) {
          return Object.hasOwn(stored, key) ? { [key]: structuredClone(stored[key]) } : {};
        },
        async set(values) {
          await Promise.resolve();
          if (writeError) {
            events.push('failed');
            throw writeError;
          }
          Object.assign(stored, structuredClone(values));
          events.push('saved');
        },
      },
    },
  };
  return { api, open, events };
}

test('archive saves both windows and tab state before closing either window', async () => {
  const { api, events } = fakeChrome();
  assert.deepEqual(await archive(api), { closed: 2 });
  assert.equal(events[0], 'saved');
  assert.deepEqual(events.filter(Number.isInteger).sort(), [11, 22]);

  const records = await history(api);
  assert.equal(records.length, 1);
  assert.deepEqual(records[0].windows, windows.map(({ tabs }) => ({ tabs })));
});

test('archive leaves every window open if storage fails', async () => {
  const writeError = new Error('Storage quota exceeded');
  const { api, open, events } = fakeChrome({ writeError });
  try {
    assert.deepEqual(await archive(api), { closed: 0 });
  } catch (error) {
    assert.equal(error, writeError);
  }
  assert.deepEqual(events, ['failed']);
  assert.deepEqual(open, windows);
  assert.deepEqual(await history(api), []);
});

test('history starts empty and lists distinct snapshots newest first', async () => {
  const { api, open } = fakeChrome();
  assert.deepEqual(await history(api), []);
  await archive(api);
  const [first] = await history(api);

  const tabs = [{ title: 'Next', url: 'https://example.net/', index: 0, pinned: true, active: true }];
  open.push({ id: 33, tabs: structuredClone(tabs) });
  await archive(api);

  const records = await history(api);
  assert.equal(records.length, 2);
  const [latest, previous] = records;
  for (const record of records) {
    assert.ok(record.id);
    assert.ok(Number.isFinite(new Date(record.createdAt).getTime()));
  }
  assert.notEqual(latest.id, previous.id);
  assert.deepEqual(latest.windows, [{ tabs }]);
  assert.deepEqual(previous, first);
});

test('a mismatched readback cannot close windows', async () => {
  const { api, events } = fakeChrome()
  api.storage.local.get = async () => ({})
  await assert.rejects(archive(api), /驗證失敗/)
  assert.deepEqual(events, ['saved'])
})

test('changed window after storage prevents removal, incognito and popups remain untouched', async () => {
  const { api, open, events } = fakeChrome()
  open.push({id: 45, incognito: true}, {id: 46, type: 'popup'})
  const write = api.storage.local.set
  api.storage.local.set = async obj => {
    await write(obj)
    open[0].tabs[0].url = 'https://changed.test/'
  }
  assert.equal((await archive(api)).closed, 0)
  assert.deepEqual(events, ['saved'])
  assert.equal((await history(api))[0].windows.length, 2)
})

test('a single unsupported tab protects all windows', async () => {
  const { api, open, events } = fakeChrome()
  open[1].tabs[0].url = 'file:///private.txt'
  await assert.rejects(archive(api), /無法保存/)
  assert.deepEqual(events, [])
})

test('changed pending destination after verification keeps every window open', async () => {
  const { api, open, events } = fakeChrome()
  open[0].tabs[0].pendingUrl = 'https://first.test/'
  const write = api.storage.local.set
  api.storage.local.set = async obj => {
    await write(obj)
    open[0].tabs[0].pendingUrl = 'https://changed.test/'
  }
  assert.equal((await archive(api)).closed, 0)
  assert.deepEqual(events, ['saved'])
  const saved = (await history(api))[0].windows[0].tabs[0]
  assert.equal(saved.url, windows[0].tabs[0].url)
  assert.equal(saved.destination, 'https://first.test/')
})
