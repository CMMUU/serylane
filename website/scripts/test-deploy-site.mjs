import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'node:test';
import { readFile } from 'node:fs/promises';
import { contentRoutes, output } from './site-locales.mjs';
import { retryRead, sourceAssetBytes, uploadedVersion, verifyStatic, verifyDownloads, verifyGithubAccelerator, STATIC_ASSETS, staticAssetManifest, verifyNotFound } from './deploy-site.mjs';

test('accelerator is verified by streaming the exact GitHub release package', async () => {
  const body = Buffer.from('signed updater bytes');
  const filename = 'Serylane_0.7.46_aarch64.app.tar.gz';
  const updater = {
    url: 'https://github.com/CMMUU/serylane/releases/download/v0.7.46/' + filename,
    size: body.length,
    sha256: createHash('sha256').update(body).digest('hex'),
  };
  const fixture = (bytes, manifest = updater) => async url => {
    if (url.endsWith('/github/latest')) return Response.json({ tag_name: 'v0.7.46', prerelease: false, draft: false });
    if (url.endsWith('/v0.7.46/latest-serylane.json')) return Response.json({ version: '0.7.46', platforms: { 'darwin-aarch64': manifest } });
    assert.ok(url.endsWith('/v0.7.46/' + filename));
    return new Response(bytes, {
      headers: { 'content-length': manifest.size, 'x-serylane-channel': 'github_accelerator' },
    });
  };
  await verifyGithubAccelerator(fixture(body));
  await assert.rejects(verifyGithubAccelerator(fixture(Buffer.alloc(body.length))), /byte identity mismatch/);
  await assert.rejects(verifyGithubAccelerator(fixture(body, { ...updater, url: 'https://example.test/' + filename })));
});

test('static byte proof includes every canonical locale page and shared theme resource', async () => {
  assert.equal(contentRoutes.size, 66);
  for (const page of contentRoutes.keys()) assert.ok(Object.hasOwn(STATIC_ASSETS, page));
  assert.ok(Object.hasOwn(STATIC_ASSETS, '/language.js'));
  assert.ok(!Object.hasOwn(STATIC_ASSETS, '/docs-comments.js'));
  for (const asset of ['/theme.js', '/atlas.js', '/atlas.css', '/assets/fiber-night.webp', '/assets/fiber-day.webp',
    '/assets/atlas-orbit.webp', '/assets/orbit-left.webp', '/assets/orbit-right.webp', '/assets/PlusJakartaSans.ttf', '/assets/OFL.txt']) {
    assert.ok(Object.hasOwn(STATIC_ASSETS, asset), asset + ': covered by the deployed byte proof');
  }
  assert.ok(Object.hasOwn(STATIC_ASSETS, '/assets/serylane-mark.png'));
  assert.ok(!Object.keys(STATIC_ASSETS).some(path => /index\.html|\/404/.test(path)));
  const manifest = await staticAssetManifest();
  assert.deepEqual(Object.keys(manifest).sort(), Object.keys(STATIC_ASSETS).sort());
  for (const [route, file] of Object.entries(STATIC_ASSETS)) {
    const expected = createHash('sha256').update(await readFile(new URL(file, output))).digest('hex');
    assert.equal(manifest[route], expected);
  }
  const marker = { sourceCommit: 'a'.repeat(40), websiteTree: 'b'.repeat(40), files: manifest };
  const fetcher = changed => async url => {
    if (url.endsWith('/build-info.json')) return Response.json(marker, { headers: { 'cache-control': 'no-store' } });
    const path = new URL(url).pathname;
    return new Response(changed === path ? 'stale localized page or theme' : await readFile(new URL(STATIC_ASSETS[path], output)));
  };
  await verifyStatic(marker, fetcher(null));
  await assert.rejects(verifyStatic(marker, fetcher('/zh/')));
  await assert.rejects(verifyStatic(marker, fetcher('/zh/docs/routing')));
  await assert.rejects(verifyStatic(marker, fetcher('/ar/docs/guide/')));
  for (const asset of ['/theme.js', '/atlas.js', '/assets/serylane-mark.png']) {
    await assert.rejects(verifyStatic(marker, fetcher(asset)));
  }
});

test('unknown English and Chinese paths must remain real noindex 404s', async () => {
  const seen = [];
  await verifyNotFound(async url => {
    seen.push(new URL(url).pathname);
    return new Response('<meta name="robots" content="noindex, follow">', { status: 404 });
  });
  assert.deepEqual(seen, ['/__serylane_missing_page__', '/zh/__serylane_missing_page__']);
  await assert.rejects(verifyNotFound(async () => new Response('<meta name="robots" content="noindex">')));
  await assert.rejects(verifyNotFound(async () => new Response('Error', { status: 404 })));
});

test('robots verification preserves Cloudflare managed policy and checks the full source portion', async () => {
  const owned = 'User-agent: *\nAllow: /\n\nSitemap: https://serylane.cmmuu.com/sitemap.xml\n';
  const prefix = '# As a condition of accessing this website, you agree\n\n# BEGIN Cloudflare Managed content\nUser-agent: GPTBot\nDisallow: /\n\n# END Cloudflare Managed Content\n\n';
  const bytes = Buffer.from(prefix + owned);
  assert.equal(sourceAssetBytes('/robots.txt', bytes).toString(), owned);
  assert.equal(sourceAssetBytes('/site.js', bytes), bytes);
  assert.equal(sourceAssetBytes('/robots.txt', Buffer.from(owned)).toString(), owned);
  assert.throws(() => sourceAssetBytes('/robots.txt', Buffer.from(prefix + prefix + owned)));
  const expected = {files:{'/robots.txt':createHash('sha256').update(owned).digest('hex')}};
  const fetcher = body => async url => url.endsWith('/build-info.json')
    ? Response.json(expected, {headers:{'cache-control':'no-store'}}) : new Response(body);
  await verifyStatic(expected, fetcher(prefix + owned));
  await assert.rejects(verifyStatic(expected, fetcher(prefix + owned.replace('Allow: /', 'Disallow: /'))));
});

test('edge propagation checks retry only reads and remain bounded', async () => {
  let reads = 0, waits = 0;
  const result = await retryRead(async () => {
    if (++reads < 4) throw new Error('Previous edge manifest');
    return 'verified';
  }, async () => { waits++; });
  assert.equal(result, 'verified');
  assert.equal(reads, 4);
  assert.equal(waits, 3);
  reads = 0; waits = 0;
  await assert.rejects(retryRead(async () => { reads++; throw new Error('Still unavailable'); }, async () => { waits++; }));
  assert.equal(reads, 6);
  assert.equal(waits, 5);
});
test('CI invokes the deployment script, not pnpm workspace deploy', async () => {
  const workflow = await readFile(new URL('../../.github/workflows/website.yml', import.meta.url), 'utf8');
  assert.match(workflow, /run: pnpm run deploy/);
  assert.doesNotMatch(workflow, /run: pnpm deploy\s*$/m);
});
test('upload parser rejects missing, duplicate and malformed IDs', () => {
  const id = 'e032654d-5513-40f7-96db-6abbac00b55b';
  assert.equal(uploadedVersion(`Uploaded assets\nWorker Version ID: ${id}\n`), id);
  for (const output of ['', `Current Version ID: ${id}`, `Worker Version ID: ${id}\nWorker Version ID: ${id}`, 'Worker Version ID: ' + '-'.repeat(36)]) {
    assert.throws(() => uploadedVersion(output));
  }
});
test('online verification requires marker AND actual bytes, never a marker alone', async () => {
  const hash = createHash('sha256').update('expected').digest('hex');
  const expected = { sourceCommit: 'a'.repeat(40), websiteTree: 'b'.repeat(40), files: { '/': hash } };
  const fetcher = (body, marker = expected, cache = 'no-store') => async url => url.endsWith('/build-info.json')
    ? Response.json(marker, { headers: { 'cache-control': cache } }) : new Response(body);
  await verifyStatic(expected, fetcher('expected'));
  await assert.rejects(verifyStatic(expected, fetcher('stale page')));
  await assert.rejects(verifyStatic(expected, fetcher('expected', { ...expected, sourceCommit: 'c'.repeat(40) })));
  await assert.rejects(verifyStatic(expected, fetcher('expected', expected, 'public')));
});

test('download verification covers six center-only routes and rejects retired overrides', async () => {
  const targets = ['windows-x64', 'windows-arm64', 'macos-x64', 'macos-arm64', 'linux-x64', 'linux-arm64'];
  const release = { version: 'v0.7.18', assets: Object.fromEntries(targets.map(t => [t, { filename: `package-${t}`, size: 1000, sha256: 'a'.repeat(64), channel: 'hk' }])) };
  const calls = [];
  const fetcher = async (url, init) => {
    if (url.endsWith('/api/releases/latest')) return Response.json(release);
    calls.push({ url, method: init.method });
    const parsed = new URL(url);
    const target = parsed.pathname.startsWith('/download/serylane/latest/') ? parsed.pathname.slice('/download/serylane/latest/'.length) : parsed.pathname.slice('/download/'.length);
    if (parsed.search) return new Response(null, { status: 400 });
    return new Response(null, { status: 302, headers: {
      'x-serylane-version': release.version, 'x-serylane-channel': 'hk', 'x-serylane-resolver': 'download-center', 'cache-control': 'no-store',
      location: `https://files.cmmuu.com/releases/serylane/${release.version}/${release.assets[target].filename}`,
    } });
  };
  await verifyDownloads(fetcher);
  assert.equal(calls.length, 8);
  assert.equal(calls.filter(c => !new URL(c.url).search).length, 6);
  assert.ok(calls.every(c => c.method === 'HEAD'));
  const mirrored = async (url, init) => {
    const response = await fetcher(url, init);
    if (response.status === 302) {
      response.headers.set('x-serylane-channel','r2');
      response.headers.set('location',response.headers.get('location').replace('files.cmmuu.com/releases/serylane','dl.cmmuu.com/serylane/stable'));
    }
    return response;
  };
  await verifyDownloads(mirrored);
  await assert.rejects(verifyDownloads(async (url, init) => {
    const response = await mirrored(url, init);
    if (response.status === 302) response.headers.set('location',response.headers.get('location').replace('/stable/','/preview/'));
    return response;
  }));
  for (const bad of ['version', 'architecture', 'host', 'query', 'channel', 'fallback', 'override']) {
    await assert.rejects(verifyDownloads(async (url, init) => {
      const response = await fetcher(url, init);
      if (!url.includes('/download/')) return response;
      const headers = new Headers(response.headers);
      if (bad === 'version') headers.set('x-serylane-version', 'v0.7.17');
      if (bad === 'architecture') headers.set('location', headers.get('location').replace('windows-x64', 'windows-arm64'));
      if (bad === 'host') headers.set('location', headers.get('location').replace('files.cmmuu.com', 'evil.example'));
      if (bad === 'query') headers.set('location', headers.get('location') + '?token=unexpected');
      if (bad === 'channel') headers.set('x-serylane-channel', 'unknown');
      if (bad === 'fallback') headers.set('x-serylane-channel', 'github');
      if (bad === 'override' && new URL(url).search) return new Response(null, { status: 302, headers: { location: 'https://github.com/CMMUU/serylane/releases/latest' } });
      if (new URL(url).search) return response;
      return new Response(null, { status: 302, headers });
    }), bad);
  }
});
