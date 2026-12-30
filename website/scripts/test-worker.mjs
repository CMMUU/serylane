import assert from 'node:assert/strict';
import { test } from 'node:test';
import { handle } from '../src/worker.ts';
import { TARGETS, HK_FILES, filenames } from '../src/releases.ts';
import { CENTER, CENTER_API } from '../src/center.ts';
import { receiptUrl, R2_STABLE } from '../src/delivery.ts';
const env = { ASSETS: { fetch: () => new Response('static-assets') } };
const request = (path, method = 'GET') => new Request('https://serylane.cmmuu.com' + path, { method });
const accelerator = '/api/update/github/';
const githubReleases = 'https://github.com/CMMUU/serylane/releases';
const tag = 'v0.7.46';
const asset = 'Serylane_0.7.46_aarch64.app.tar.gz';
const cdn = 'https://release-assets.githubusercontent.com/github-fixture/asset?temporary=1';

test('GitHub accelerator resolves the stable tag and streams the fixed release bytes through its cache', async () => {
  const calls = [];
  const data = new TextEncoder().encode('updater package bytes');
  const fetcher = async (url, init) => {
    calls.push([url, init.method]);
    assert.equal(init.redirect, 'manual');
    assert.deepEqual(init.headers, { 'Accept-Encoding': 'identity' });
    if (url.endsWith('/latest/download/latest-serylane.json')) {
      return Response.redirect(githubReleases + '/download/' + tag + '/latest-serylane.json');
    }
    if (url === githubReleases + '/download/' + tag + '/' + asset) return Response.redirect(cdn);
    assert.equal(url, cdn);
    return new Response(data, { headers: { 'Content-Length': String(data.length) } });
  };
  const cache = new Map();
  const tasks = [];
  const edge = {
    cache: {
      match: async key => cache.get(key)?.clone(),
      put: async (key, response) => { cache.set(key, new Response(await response.arrayBuffer(), response)); },
    },
    waitUntil: task => tasks.push(task),
  };
  const metadata = await handle(request(accelerator + 'latest'), env, fetcher, edge);
  assert.equal(metadata.status, 200);
  assert.deepEqual(await metadata.json(), {
    tag_name: tag, draft: false, prerelease: false, assets: [{ name: 'latest-serylane.json' }],
  });
  assert.deepEqual(calls, [[githubReleases + '/latest/download/latest-serylane.json', 'HEAD']]);
  const response = await handle(request(accelerator + tag + '/' + asset), env, fetcher, edge);
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('location'), null);
  assert.equal(response.headers.get('x-serylane-channel'), 'github_accelerator');
  assert.deepEqual(new Uint8Array(await response.arrayBuffer()), data);
  await Promise.all(tasks);
  const repeat = await handle(request(accelerator + tag + '/' + asset, 'HEAD'), env, fetcher, edge);
  assert.equal(repeat.headers.get('content-length'), String(data.length));
  assert.equal(await repeat.text(), '');
  assert.equal(calls.length, 3, 'reuse the fixed-version edge cache');
});

test('GitHub accelerator rejects external URLs, mutable paths and foreign redirects', async () => {
  const noFetch = async () => assert.fail('untrusted request reached GitHub');
  for (const path of [
    'v0.7.46/https%3A%2F%2Fgithub.com',
    'v0.7.45/' + asset,
    'v0.7.46/' + asset + '/extra',
    'v0.7.46/other-repository.zip',
    'v0.7.46-rc.1/latest-serylane.json',
  ]) {
    assert.equal((await handle(request(accelerator + path), env, noFetch)).status, 404);
  }
  assert.equal((await handle(request(accelerator + 'latest?url=https://example.test'), env, noFetch)).status, 400);
  assert.equal((await handle(request(accelerator + 'latest', 'POST'), env, noFetch)).status, 405);
  let fetches = 0;
  const foreign = async () => {
    fetches++;
    return Response.redirect('https://release-assets.githubusercontent.com.example.test/fixture');
  };
  assert.equal((await handle(request(accelerator + tag + '/' + asset), env, foreign)).status, 503);
  assert.equal(fetches, 1);
  const tooLarge = async () => new Response('fixture', { headers: { 'content-length': '268435457' } });
  assert.equal((await handle(request(accelerator + tag + '/' + asset), env, tooLarge)).status, 503);
});

function fixture(version = 'v0.7.33') {
  const names = filenames(version);
  return { schemaVersion: 1, project: 'serylane', version, checkedAt: new Date().toISOString(), source: 'github',
    assets: Object.fromEntries(TARGETS.map((target, i) => [target, {
      filename: names[target], size: 1000 + i, sha256: 'a'.repeat(64), channel: 'hk',
      hkAvailable: true, domesticAvailable: true, giteeAvailable: false,
      fileUrl: `${HK_FILES}/${version}/${names[target]}`,
      downloadUrl: `${CENTER}/download/serylane/latest/${target}`,
    }])) };
}
function upstream(data, override = () => undefined) {
  const calls = [];
  const fetcher = async (url, init) => {
    calls.push({ url, method: init.method });
    assert.equal(init.redirect, 'manual');
    assert.equal(init.cache, 'no-store');
    assert.ok(init.signal);
    assert.ok(!init.headers.Authorization && !init.headers.Cookie);
    const altered = await override(url, init);
    if (altered) return altered;
    if (url === CENTER_API) return Response.json(data);
    if (url === receiptUrl(data.version)) return new Response(null, { status: 404 });
    const asset = Object.values(data.assets).find(a => url === a.fileUrl);
    assert.ok(asset, 'No alternate source may be called');
    assert.equal(init.method, 'HEAD', 'Never download installer bodies in the website worker');
    return new Response(null, { headers: { 'content-length': String(asset.size), 'content-type': 'application/octet-stream' } });
  };
  return { fetcher, calls };
}
function noCache(response) {
  assert.match(response.headers.get('cache-control'), /no-store/);
  assert.equal(response.headers.get('cdn-cache-control'), 'no-store');
  assert.equal(response.headers.get('x-robots-tag'), 'noindex');
}
test('six center-only routes and resolve APIs preserve version and exact architecture; provenance is not a download channel', async () => {
  const data = fixture();
  for (const target of TARGETS) for (const method of ['GET', 'HEAD']) for (const prefix of ['/download/', '/api/download/']) {
    const { fetcher, calls } = upstream(data);
    const reply = await handle(request(prefix + target, method), env, fetcher);
    const api = prefix.startsWith('/api');
    assert.equal(reply.status, api ? 200 : 302);
    assert.equal(reply.headers.get('x-serylane-version'), data.version);
    assert.equal(reply.headers.get('x-serylane-channel'), 'hk');
    assert.equal(reply.headers.get('x-serylane-resolver'), 'download-center');
    if (api && method === 'GET') assert.deepEqual(await reply.json(), { version: data.version, channel: 'hk', url: data.assets[target].fileUrl });
    else if (!api) assert.equal(reply.headers.get('location'), data.assets[target].fileUrl);
    if (method === 'HEAD') assert.equal(await reply.text(), '');
    noCache(reply);
    assert.deepEqual(calls, [{ url: CENTER_API, method: 'GET' }, { url: receiptUrl(data.version), method: 'GET' }, { url: data.assets[target].fileUrl, method: 'HEAD' }]);
  }
});
test('catalog is refreshed each request; source publishing a new version never uses a stored snapshot', async () => {
  for (const version of ['v0.7.33', 'v0.7.34']) {
    const data = fixture(version);
    const { fetcher, calls } = upstream(data);
    const reply = await handle(request('/api/releases/latest'), env, fetcher);
    assert.equal(reply.status, 200);
    assert.equal((await reply.json()).version, version);
    assert.deepEqual(calls, [{ url: CENTER_API, method: 'GET' }]);
    noCache(reply);
  }
});
test('historical archive names are not rewritten', async () => {
  const data = fixture('v0.7.6');
  const { fetcher } = upstream(data);
  const reply = await handle(request('/download/windows-x64'), env, fetcher);
  assert.equal(reply.headers.get('location'), HK_FILES + '/v0.7.6/RouteDeck_0.7.6_x64-setup.exe');
});
test('retired channels, version overrides and unknown query parameters fail before networking', async () => {
  const fetcher = () => assert.fail('Invalid request must not fetch');
  for (const path of ['/download/windows-x64', '/api/download/windows-x64', '/api/releases/latest']) {
    for (const query of ['?channel=github', '?channel=gitee', '?channel=hk', '?version=v0.7.33', '?url=https://evil.example', '?channel=github&channel=hk']) {
      const reply = await handle(request(path + query), env, fetcher);
      assert.equal(reply.status, 400);
      noCache(reply);
    }
  }
});
test('invalid routes and methods fail locally; static assets are delegated', async () => {
  const fetcher = () => assert.fail('Must not fetch');
  assert.equal(await (await handle(request('/docs/'), env, fetcher)).text(), 'static-assets');
  for (const path of ['/download/windows-x86', '/download/windows-x64/extra', '/api/nope']) assert.equal((await handle(request(path), env, fetcher)).status, 404);
  const post = await handle(request('/download/windows-x64', 'POST'), env, fetcher);
  assert.equal(post.status, 405);
  assert.equal(post.headers.get('allow'), 'GET, HEAD');
  assert.equal(await (await handle(request('/api/nope', 'HEAD'), env, fetcher)).text(), '');
});
test('center failures produce retryable 503, no other source and no sensitive details', async () => {
  for (const failure of ['network', 'redirect', 'status', 'malformed', 'oversized-header', 'oversized-body']) {
    for (const path of ['/download/windows-x64', '/api/download/windows-x64', '/api/releases/latest']) {
      const calls = [];
      const fetcher = async (url, init) => {
        calls.push(url);
        assert.equal(url, CENTER_API);
        assert.equal(init.redirect, 'manual');
        if (failure === 'network') throw new Error('secret-token https://evil.example/private');
        if (failure === 'redirect') return new Response(null, { status: 302, headers: { location: 'https://github.com/CMMUU/serylane/releases/latest' } });
        if (failure === 'status') return new Response('secret-token', { status: 503 });
        if (failure === 'malformed') return new Response('secret-token');
        if (failure === 'oversized-header') return new Response('{}', { headers: { 'content-length': String(256 * 1024 + 1) } });
        return new Response(' '.repeat(256 * 1024 + 1));
      };
      const reply = await handle(request(path), env, fetcher);
      assert.equal(reply.status, 503, failure);
      assert.equal(reply.headers.get('retry-after'), '30');
      noCache(reply);
      const body = await reply.text();
      assert.match(body, /重试/);
      if (path.startsWith('/download/')) {
        assert.match(reply.headers.get('content-type'), /^text\/html/);
        assert.match(body, /<html lang="en" data-theme="system">/);
        assert.match(body, /The download center is temporarily unavailable\./);
        assert.match(body, /No download was started\./);
        assert.match(body, /<section lang="zh-CN"/);
        assert.match(body, /本次没有开始下载。/);
        assert.match(body, /href="\/#download"/);
        assert.match(body, /href="\/zh\/#download"/);
        assert.match(body, /<link rel="stylesheet" href="\/styles\.css">/);
        assert.doesNotMatch(body, /<script|\sstyle=|\son\w+=/i);
        assert.equal(reply.headers.get('content-security-policy'), "default-src 'none'; style-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'");
      } else {
        assert.deepEqual(JSON.parse(body), { error: 'LATEST_UNAVAILABLE', message: '下载中心暂时无法确认最新正式版，请稍后重试。' });
      }
      assert.doesNotMatch(body, /github|gitee|secret-token|evil\.example/i);
      assert.deepEqual(calls, [CENTER_API]);
    }
  }
});
test('reject malformed, stale, wrong-architecture and foreign-source metadata without fallback', async () => {
  const mutations = [
    d => { d.version = 'v0.7.34-beta.1'; },
    d => { d.version = 'v00.7.34'; },
    d => { d.checkedAt = new Date(Date.now() - 61000).toISOString(); },
    d => { d.checkedAt = new Date(Date.now() + 61000).toISOString(); },
    d => { d.checkedAt = 'invalid'; },
    d => { d.project = 'other'; },
    d => { d.schemaVersion = 2; },
    d => { delete d.assets['macos-x64']; },
    d => { d.assets.other = {}; },
    ...['filename', 'sha256', 'size'].map(field => d => { d.assets['windows-x64'][field] = field === 'size' ? -1 : 'incorrect'; }),
    d => { d.assets['windows-x64'].size = 2 * 1024 ** 3 + 1; },
    d => { d.assets['windows-x64'].size = 1.5; },
    d => { d.assets['macos-x64'].filename = d.assets['macos-arm64'].filename; },
    d => { d.assets['windows-x64'].channel = 'github'; d.assets['windows-x64'].fileUrl = 'https://github.com/CMMUU/serylane/releases/download/v0.7.33/Serylane_0.7.33_x64-setup.exe'; },
    d => { d.assets['windows-x64'].channel = 'gitee'; },
    d => { d.assets['windows-x64'].hkAvailable = false; },
    d => { d.assets['windows-x64'].giteeAvailable = true; },
    d => { d.assets['windows-x64'].downloadUrl += '?channel=github'; },
    ...['https://evil.example/package.exe', 'https://files.cmmuu.com.evil.example/package.exe',
      'https://user:password@files.cmmuu.com/releases/serylane/v0.7.33/Serylane_0.7.33_x64-setup.exe',
      HK_FILES + '/v0.7.32/Serylane_0.7.32_x64-setup.exe',
      HK_FILES + '/v0.7.33/Serylane_0.7.33_arm64-setup.exe',
      HK_FILES + '/v0.7.33/Serylane_0.7.33_x64-setup.exe?channel=github',
      HK_FILES + '/v0.7.33/Serylane_0.7.33_x64-setup.exe#fragment'].map(url => d => { d.assets['windows-x64'].fileUrl = url; }),
  ];
  for (const mutate of mutations) {
    const data = fixture(); mutate(data);
    const { fetcher, calls } = upstream(data);
    const reply = await handle(request('/download/windows-x64'), env, fetcher);
    assert.equal(reply.status, 503, mutate.toString());
    assert.deepEqual(calls, [{ url: CENTER_API, method: 'GET' }]);
  }
});
test('archive HEAD must confirm exact size and non-HTML file, with no redirects', async () => {
  const data = fixture();
  const bad = [
    new Response(null, { status: 404 }),
    new Response(null, { status: 302, headers: { location: 'https://github.com/CMMUU/serylane/releases/download/v0.7.33/Serylane_0.7.33_x64-setup.exe' } }),
    new Response(null, { status: 302, headers: { location: data.assets['windows-arm64'].fileUrl } }),
    new Response(null, { headers: { 'content-length': '999', 'content-type': 'application/octet-stream' } }),
    new Response(null, { headers: { 'content-length': '1000', 'content-type': 'text/html' } }),
    new Response(null, { headers: { 'content-length': '1000', 'content-type': 'application/json' } }),
    new Response(null, { headers: { 'content-type': 'application/octet-stream' } }),
    new Response(null, { headers: { 'content-length': '1000' } }),
    new Response(null, { headers: { 'content-length': '1000', 'content-type': 'application/octet-stream', location: data.assets['windows-arm64'].fileUrl } }),
  ];
  for (const response of bad) {
    const { fetcher, calls } = upstream(data, url => url === data.assets['windows-x64'].fileUrl ? response : undefined);
    const reply = await handle(request('/download/windows-x64', 'HEAD'), env, fetcher);
    assert.equal(reply.status, 503);
    assert.equal(await reply.text(), '');
    assert.deepEqual(calls, [{ url: CENTER_API, method: 'GET' }, { url: receiptUrl(data.version), method: 'GET' },
      { url: data.assets['windows-x64'].fileUrl, method: 'HEAD' }]);
  }
});

test('retired comment routes return no-store 404 without contacting GitHub or the edge cache', async () => {
  const noFetch = () => assert.fail('Retired comments must not make any upstream request');
  const unusedCache = () => assert.fail('Retired comments must not read or update the edge cache');
  const edge = { cache: { match: unusedCache, put: unusedCache }, waitUntil: unusedCache };
  for (const base of ['/api/docs/comments', '/api/docs/zh-hant/comments']) {
    for (const path of [base, base + '?page=2', base + '/']) {
      for (const method of ['GET', 'HEAD', 'POST']) {
        const reply = await handle(request(path, method), env, noFetch, edge);
        assert.equal(reply.status, 404, method + ' ' + path);
        assert.match(reply.headers.get('cache-control'), /no-store/);
        if (method === 'HEAD') assert.equal(await reply.text(), '');
        else assert.deepEqual(await reply.json(), { error: 'NOT_FOUND' });
      }
    }
  }
});

function r2Fixture(data) {
  const assets = Object.fromEntries(TARGETS.map(key => {
    const { filename, size, sha256 } = data.assets[key];
    return [key, { filename, size, sha256, etag: '1'.repeat(32) }];
  }));
  return { project: 'serylane', schemaVersion: 1, channel: 'stable', version: data.version, assets };
}
function r2Headers(file) {
  return { 'content-type': 'application/octet-stream', 'content-length': String(file.size),
    etag: `"${file.etag}"`, 'content-disposition': `attachment; filename="${file.filename}"` };
}
test('release receipts authorize only the exact six stable objects; Worker checks storage before redirect or JSON', async () => {
  const data = fixture(), good = r2Fixture(data);
  for (const key of TARGETS) for (const method of ['GET', 'HEAD']) for (const prefix of ['/download/', '/api/download/']) {
    const row = good.assets[key], url = `${R2_STABLE}/${data.version}/${row.filename}`;
    const { fetcher, calls } = upstream(data, path => {
      if (path === receiptUrl(data.version)) return Response.json(good);
      if (path === url) return new Response(null, { headers: r2Headers(row) });
    });
    const res = await handle(request(prefix + key, method), env, fetcher);
    assert.equal(res.headers.get('x-serylane-channel'), 'r2');
    assert.equal(res.headers.get('x-serylane-version'), data.version);
    noCache(res);
    if (prefix === '/download/') {
      assert.equal(res.status,302); assert.equal(res.headers.get('location'),url);
    } else if (method === 'GET') assert.deepEqual(await res.json(), { version:data.version, channel:'r2', url });
    assert.deepEqual(calls, [{ url:CENTER_API,method:'GET' }, { url:receiptUrl(data.version),method:'GET' }, { url,method:'HEAD' }]);
  }
});
test('missing or stale proof and storage faults use only the original same-file archive', async () => {
  const data = fixture(), key = 'macos-arm64', good = r2Fixture(data);
  const url = `${R2_STABLE}/${data.version}/${good.assets[key].filename}`;
  for (const issue of ['schema','project','version','preview','partial','size','filename','digest','redirect','timeout','oversize',
      'missing','etag','moved','body','length','disposition','offline']) {
    const receipt = structuredClone(good);
    if (issue === 'schema') receipt.schemaVersion = 0;
    if (issue === 'project') receipt.project = 'other';
    if (issue === 'version') receipt.version = 'v0.7.34';
    if (issue === 'preview') receipt.channel = 'preview';
    if (issue === 'partial') delete receipt.assets['windows-x64'];
    if (issue === 'size') receipt.assets[key].size++;
    if (issue === 'filename') receipt.assets[key].filename = receipt.assets['macos-x64'].filename;
    if (issue === 'digest') receipt.assets[key].sha256 = '0'.repeat(64);
    const { fetcher, calls } = upstream(data, path => {
      if (path === receiptUrl(data.version)) {
        if (issue === 'redirect') return Response.redirect('https://example.test/receipt');
        if (issue === 'timeout') throw new Error('timeout');
        if (issue === 'oversize') return Response.json({ ...receipt, padding:' '.repeat(8192) });
        return Response.json(receipt);
      }
      if (path !== url) return;
      const headers = r2Headers(good.assets[key]);
      if (issue === 'missing') return new Response(null, {status:404});
      if (issue === 'offline') throw new Error('offline');
      if (issue === 'etag') headers.etag = '"0"';
      if (issue === 'moved') headers.location = 'https://example.test/redirect';
      if (issue === 'body') headers['content-type'] = 'text/html';
      if (issue === 'length') headers['content-length'] = '2';
      if (issue === 'disposition') headers['content-disposition'] = 'attachment; filename="other"';
      return new Response(null,{headers});
    });
    const res = await handle(request('/download/' + key), env, fetcher);
    assert.equal(res.headers.get('location'), data.assets[key].fileUrl, issue);
    assert.equal(res.headers.get('x-serylane-channel'), 'hk');
    assert.equal(calls.at(-1).url, data.assets[key].fileUrl);
    assert.equal(calls.some(c => c.url === url), ['missing','etag','moved','body','length','disposition','offline'].includes(issue));
  }
});
