import assert from 'node:assert/strict';
import test from 'node:test';
import { inspect } from './sessions.mjs';

const httpsUrl = 'https://example.com/lesson';

function inspectTab(url, pendingUrl) {
  const tab = { id: 11, windowId: 1, index: 0, active: true, url, pendingUrl };
  return inspect({
    windows: {
      async getAll() {
        return [{ id: 1, type: 'normal', incognito: false, tabs: [tab] }];
      },
    },
  });
}

test('inspect uses a pending HTTPS URL when the current URL is empty', async () => {
  const result = await inspectTab('', httpsUrl);
  assert.equal(result.windows[0].tabs[0].url, httpsUrl);
});

test('inspect preserves the URL during a same-URL reload', async () => {
  const result = await inspectTab(httpsUrl, httpsUrl);
  assert.equal(result.windows[0].tabs[0].url, httpsUrl);
});

test('inspect blocks closing a safe page with a pending javascript: URL', async () => {
  await assert.rejects(inspectTab(httpsUrl, 'javascript:void(0)'));
});
