// Production updates intentionally never run `deploy` or `triggers deploy`:
// the existing custom-domain/DNS binding must not be rewritten.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { contentRoutes, output } from './site-locales.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const repository = 'CMMUU/serylane';
const origin = 'https://serylane.cmmuu.com';
const account = '97eb9abaee45ec161253c18426b7b51b';
const sha256 = data => createHash('sha256').update(data).digest('hex');
const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8', windowsHide: true }).trim();

export function uploadedVersion(output) {
  const matches = [...output.matchAll(/^Worker Version ID:\s*([a-f0-9-]{36})\s*$/gm)];
  assert.equal(matches.length, 1, 'Upload must return exactly one Worker version ID');
  assert.match(matches[0][1], /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/);
  return matches[0][1];
}

export function sourceAssetBytes(path, bytes) {
  if (path !== '/robots.txt') return bytes;
  // Cloudflare's existing managed robots policy prepends its own section.
  // Keep that policy enabled; compare our complete original file after it.
  const content = bytes.toString('utf8');
  const start = '# BEGIN Cloudflare Managed content\n';
  const end = '# END Cloudflare Managed Content\n\n';
  if (!content.includes(start)) return bytes;
  assert.ok(content.startsWith('# As a condition of accessing this website,'), 'Unexpected robots prefix');
  assert.equal(content.split(start).length, 2, 'Ambiguous managed robots start');
  assert.equal(content.split(end).length, 2, 'Ambiguous managed robots end');
  assert.ok(content.indexOf(end) > content.indexOf(start));
  return Buffer.from(content.slice(content.indexOf(end) + end.length));
}

async function request(url, options = {}) {
  return fetch(url, { redirect: 'manual', cache: 'no-store', signal: AbortSignal.timeout(30000), ...options });
}
async function currentMain() {
  const headers = { Accept: 'application/vnd.github+json', 'User-Agent': 'serylane-website-sync' };
  if (process.env.GITHUB_TOKEN) headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  const response = await request(`https://api.github.com/repos/${repository}/git/ref/heads/main`, { headers });
  assert.equal(response.status, 200, 'Cannot confirm current trusted main');
  return (await response.json()).object.sha;
}
// Canonical routes only: Static Assets redirects /zh/index.html to /zh/.
// Keep all localized content and critical shared resources in the byte proof.
export const STATIC_ASSETS = Object.freeze({
  ...Object.fromEntries([...contentRoutes].map(([route, { file }]) => [route, file])),
  '/site.js': 'site.js', '/language.js': 'language.js', '/theme.js': 'theme.js', '/styles.css': 'styles.css',
  '/atlas.js': 'atlas.js', '/atlas.css': 'atlas.css',
  ...Object.fromEntries(['fiber-day.webp', 'fiber-night.webp', 'atlas-orbit.webp', 'orbit-left.webp', 'orbit-right.webp',
    'PlusJakartaSans.ttf', 'OFL.txt'].map(name => ['/assets/' + name, 'assets/' + name])),
  '/robots.txt': 'robots.txt', '/sitemap.xml': 'sitemap.xml',
  '/assets/serylane-mark.png': 'assets/serylane-mark.png', '/favicon.png': 'favicon.png',
});
export async function staticAssetManifest() {
  return Object.fromEntries(await Promise.all(Object.entries(STATIC_ASSETS)
    .map(async ([route, path]) => [route, sha256(await readFile(new URL(path, output)))])));
}
export async function verifyNotFound(fetcher = request) {
  for (const path of ['/__serylane_missing_page__', '/zh/__serylane_missing_page__']) {
    const response = await fetcher(origin + path);
    assert.equal(response.status, 404, 'Unknown routes must return a real 404, not an SEO soft-404');
    assert.match(await response.text(), /<meta name="robots" content="noindex/, 'Error pages must not be indexed');
  }
}
export async function verifyStatic(expected, fetcher = request) {
  const marker = await fetcher(`${origin}/build-info.json`);
  assert.equal(marker.status, 200, 'Live build marker missing');
  assert.match(marker.headers.get('cache-control') ?? '', /no-store/);
  assert.deepEqual(await marker.json(), expected, 'Live site does not match the requested source');
  for (const [path, hash] of Object.entries(expected.files)) {
    const response = await fetcher(origin + path);
    assert.equal(response.status, 200, `Live page unavailable: ${path}`);
    assert.equal(sha256(sourceAssetBytes(path, Buffer.from(await response.arrayBuffer()))), hash, `Live content differs: ${path}`);
  }
}
export async function verifyDownloads(fetcher = request) {
  const catalog = await fetcher(origin + '/api/releases/latest');
  assert.equal(catalog.status, 200, 'Latest release lookup failed; deployment is not fully verified');
  const release = await catalog.json();
  assert.match(release.version, /^v\d+\.\d+\.\d+$/);
  const targets = ['windows-x64', 'windows-arm64', 'macos-x64', 'macos-arm64', 'linux-x64', 'linux-arm64'];
  assert.deepEqual(Object.keys(release.assets).sort(), [...targets].sort());
  const archive = 'https://files.cmmuu.com/releases/serylane';
  // The six same-origin adapters are the only product download entries.
  // HEAD only: never fetch installer bodies during deployment verification.
  for (const target of targets) {
    const asset = release.assets[target];
    assert.equal(asset.channel, 'hk', 'Catalog contains a non-center download source');
    assert.match(asset.sha256, /^[a-f0-9]{64}$/);
    assert.ok(Number.isSafeInteger(asset.size) && asset.size > 0);
    const response = await fetcher(`${origin}/download/${target}`, { method: 'HEAD' });
    assert.equal(response.status, 302, `Center download not verified: ${target}`);
    assert.match(response.headers.get('cache-control') ?? '', /no-store/);
    assert.equal(response.headers.get('x-serylane-version'), release.version, 'Release changed during verification; rerun');
    const channel = response.headers.get('x-serylane-channel');
    assert.ok(channel === 'hk' || channel === 'r2', 'Alternate download source rejected');
    const storage = channel === 'r2' ? 'https://dl.cmmuu.com/serylane/stable' : archive;
    assert.equal(response.headers.get('x-serylane-resolver'), 'download-center');
    assert.equal(response.headers.get('location'), `${storage}/${release.version}/${asset.filename}`,
      `Version/architecture identity differs: ${target}`);
  }
  for (const channel of ['github', 'gitee']) {
    const response = await fetcher(`${origin}/download/windows-x64?channel=${channel}`, { method: 'HEAD' });
    assert.equal(response.status, 400, 'Retired channel override must be rejected');
    assert.equal(response.headers.get('location'), null);
  }
  console.log(`Verified latest release ${release.version}, all six center-only architecture routes, and rejected retired channel overrides.`);

}

export async function verifyGithubAccelerator(fetcher = request) {
  const endpoint = origin + '/api/update/github';
  const metadata = await fetcher(endpoint + '/latest');
  assert.equal(metadata.status, 200, 'GitHub accelerator could not resolve a stable release');
  const { tag_name: tag, prerelease, draft } = await metadata.json();
  assert.match(tag, /^v\d+\.\d+\.\d+$/);
  assert.equal(prerelease, false);
  assert.equal(draft, false);
  const manifestResponse = await fetcher(endpoint + '/' + tag + '/latest-serylane.json');
  assert.equal(manifestResponse.status, 200, 'GitHub accelerator manifest unavailable');
  const manifest = await manifestResponse.json();
  assert.equal('v' + manifest.version, tag);
  const canonical = 'https://github.com/CMMUU/serylane/releases/download/' + tag + '/';
  const update = manifest.platforms['darwin-aarch64'];
  const expectedFile = 'Serylane_' + manifest.version + '_aarch64.app.tar.gz';
  assert.equal(update.url, canonical + expectedFile);
  assert.ok(Number.isSafeInteger(update.size) && update.size > 0 && update.size <= 256 * 1024 * 1024);
  assert.match(update.sha256, /^[a-f0-9]{64}$/);
  const response = await fetcher(endpoint + '/' + tag + '/' + expectedFile, {
    signal: AbortSignal.timeout(180000),
  });
  assert.equal(response.status, 200, 'GitHub accelerator did not stream the package');
  assert.equal(response.headers.get('x-serylane-channel'), 'github_accelerator');
  assert.equal(Number(response.headers.get('content-length')), update.size);
  const digest = createHash('sha256');
  let size = 0;
  for await (const chunk of response.body) {
    size += chunk.length;
    assert.ok(size <= update.size, 'GitHub accelerator delivered extra bytes');
    digest.update(chunk);
  }
  assert.equal(size, update.size);
  assert.equal(digest.digest('hex'), update.sha256, 'GitHub accelerator byte identity mismatch');
  console.log('Verified GitHub accelerator ' + tag + ', macOS ARM64, ' + size + ' bytes and SHA-256.');
}

export async function retryRead(check, wait = () => new Promise(resolve => setTimeout(resolve, 15000))) {
  // Edge activation can briefly return the previous asset manifest. Retry only
  // reads for up to 75 seconds; never repeat an upload or deployment write.
  const attempts = 6;
  for (let attempt = 1; attempt <= attempts; attempt++) {
    try { return await check(); } catch (error) {
      if (attempt === attempts) throw error;
      console.log(`Live verification not ready; retry ${attempt}/${attempts - 1}.`);
      await wait();
    }
  }
}
export async function main() {
  assert.ok(!process.env.GITHUB_REPOSITORY || process.env.GITHUB_REPOSITORY === repository);
  assert.ok(!process.env.CLOUDFLARE_ACCOUNT_ID || process.env.CLOUDFLARE_ACCOUNT_ID === account);
  if (process.env.CI) assert.ok(process.env.CLOUDFLARE_API_TOKEN, 'Missing CLOUDFLARE_API_TOKEN: website was NOT deployed');
  assert.equal(git('status', '--porcelain', '--untracked-files=all'), '', 'Commit reviewed source before deploying');
  const commit = git('rev-parse', 'HEAD');
  assert.equal(commit, await currentMain(), 'Refusing to deploy a stale/non-main revision');
  const config = JSON.parse(await readFile(root + 'wrangler.jsonc', 'utf8'));
  assert.equal(config.name, 'serylane-website');
  assert.deepEqual(config.routes, [{ pattern: 'serylane.cmmuu.com', custom_domain: true }]);
  const files = await staticAssetManifest();
  const expected = { sourceCommit: commit, websiteTree: git('rev-parse', 'HEAD:website'), files };
  // Generated deployment artifact; ignored by Git, no credentials or user data.
  await writeFile(new URL('build-info.json', output), JSON.stringify(expected) + '\n');
  const run = args => {
    try {
      return execFileSync(process.execPath, [root + 'node_modules/wrangler/bin/wrangler.js', ...args], {
        cwd: root, encoding: 'utf8', windowsHide: true, timeout: 600000,
        env: { ...process.env, CLOUDFLARE_ACCOUNT_ID: account, WRANGLER_SEND_METRICS: 'false', NO_COLOR: '1' },
        stdio: ['ignore', 'pipe', 'pipe'],
      });
    } catch { throw new Error('Wrangler step failed; no automatic retry or DNS changes. Inspect Cloudflare deployment state before retrying.'); }
  };
  run(['versions', 'upload', '--dry-run']);
  console.log('Validated website bundle; uploading to the existing Worker.');
  const version = uploadedVersion(run(['versions', 'upload', '--keep-vars', '--message', `Website source ${commit}`]));
  console.log(`Uploaded Worker version ${version}; not yet serving traffic.`);
  assert.equal(commit, await currentMain(), 'Main changed during upload; version was NOT activated');
  run(['versions', 'deploy', `${version}@100`, '--yes', '--message', `Website source ${commit}`]);
  console.log(`Activated ${version}. Verifying public site before reporting success.`);
  await retryRead(() => verifyStatic(expected));
  await retryRead(verifyNotFound);
  await retryRead(verifyDownloads);
  await retryRead(verifyGithubAccelerator);
  console.log(`Website synchronized and verified: ${origin}, source ${commit}, Worker ${version}`);
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch(error => { console.error(error.message); process.exitCode = 1; });
}
