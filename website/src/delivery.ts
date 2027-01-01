import { CENTER, verifyCenterAsset } from './center.ts';
import type { CenterCatalog } from './center.ts';
import { TARGETS, boundedText } from './releases.ts';
import type { Fetcher, Target } from './releases.ts';

export const R2_STABLE = 'https://dl.cmmuu.com/serylane/stable';
export const receiptUrl = (version: string) => `${CENTER}/assets/serylane-r2-${version}.json`;

// The center publishes this immutable receipt only after a full readback of
// all six installers. It can confirm a catalog, never name a file or upstream.
export function receiptMatches(value: unknown, catalog: CenterCatalog): value is {
  assets: Record<Target, { etag: string }>;
} {
  const r = value as { schemaVersion?: number; project?: string; channel?: string; version?: string;
    assets?: Record<string, { filename?: string; size?: number; sha256?: string; etag?: string }> };
  if (r?.schemaVersion !== 1 || r.project !== 'serylane' || r.channel !== 'stable' ||
      r.version !== catalog.version || !r.assets || Object.keys(r.assets).length !== TARGETS.length) return false;
  return TARGETS.every(key => {
    const row = r.assets?.[key], original = catalog.assets[key];
    return row?.filename === original.filename && row.size === original.size && row.sha256 === original.sha256
      && typeof row.etag === 'string' && /^[a-f0-9]{32}$/.test(row.etag);
  });
}

async function mirrored(fetcher: Fetcher, catalog: CenterCatalog, target: Target) {
  const signal = AbortSignal.timeout(3200);
  const get = (url: string, method: 'GET' | 'HEAD') => fetcher(url, {
    method, redirect: 'manual', cache: 'no-store', signal, headers: { Accept: method === 'GET' ? 'application/json' : '*/*' },
  });
  const proof = await get(receiptUrl(catalog.version), 'GET');
  if (proof.redirected || proof.headers.has('location') || !/^application\/json\b/i.test(proof.headers.get('content-type') ?? '')) {
    await proof.body?.cancel();
    return;
  }
  const data: unknown = JSON.parse(await boundedText(proof, 8192));
  if (!receiptMatches(data, catalog)) return;
  const file = catalog.assets[target];
  const url = `${R2_STABLE}/${catalog.version}/${file.filename}`;
  const reply = await get(url, 'HEAD');
  await reply.body?.cancel();
  // ETag is a storage identity check, not a substitute for the SHA-256 above.
  if (reply.status === 200 && !reply.redirected && !reply.headers.has('location')
      && reply.headers.get('content-length') === String(file.size)
      && reply.headers.get('content-type') === 'application/octet-stream'
      && reply.headers.get('content-disposition') === `attachment; filename="${file.filename}"`
      && reply.headers.get('etag') === `"${data.assets[target].etag}"`) return url;
}

export async function resolveDelivery(fetcher: Fetcher, catalog: CenterCatalog, target: Target) {
  const url = await mirrored(fetcher, catalog, target).catch(() => undefined);
  if (url) return { channel: 'r2', url } as const;
  const asset = catalog.assets[target];
  await verifyCenterAsset(fetcher, asset);
  return { channel: 'hk', url: asset.fileUrl } as const;
}
