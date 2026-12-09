// Authenticated WebSocket RPC helpers for bot portrait sidecars:
// - `useFaceDataUrl`: loads verified 256x256 PNGs as `data:image/png;base64,...` via `bot_face_get`
//   (compatible with both the Mac Tauri webview under `img-src 'self' data:` and paired browsers),
//   with an in-memory LRU cache keyed by `(kind, id, sha16)`, in-flight deduplication, and a
//   2-slot concurrency cap so opening a large roster never saturates background WS jobs.
// - `uploadBotFace`: enforces the 10 MiB limit client-side before reading and uploads in 192 KiB
//   pieces (`bot_face_upload`, 256 KiB base64 per frame) to stay well under the 1 MiB WS cap.
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { askCore, useTeamNow } from '../lead/lead';

export const MAX_FACE_BYTES = 10 * 1024 * 1024;
const FACE_PIECE_BYTES = 192 * 1024;
const MAX_CACHE_ENTRIES = 128;
const MAX_FACE_GET_CONCURRENCY = 2;

const cache = new Map<string, string>();
const inflight = new Map<string, Promise<string | null>>();
let faceGetActive = 0;
const faceGetQueue: Array<() => void> = [];

function acquireFaceGetSlot(): Promise<void> {
  if (faceGetActive < MAX_FACE_GET_CONCURRENCY) {
    faceGetActive += 1;
    return Promise.resolve();
  }
  return new Promise((resolve) => {
    faceGetQueue.push(() => {
      faceGetActive += 1;
      resolve();
    });
  });
}

function releaseFaceGetSlot() {
  faceGetActive = Math.max(0, faceGetActive - 1);
  const next = faceGetQueue.shift();
  if (next) next();
}

function encodeBase64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(s);
}

function cacheSet(key: string, url: string) {
  if (cache.has(key)) cache.delete(key);
  cache.set(key, url);
  while (cache.size > MAX_CACHE_ENTRIES) {
    const oldest = cache.keys().next().value;
    if (oldest !== undefined) cache.delete(oldest);
    else break;
  }
}

function fetchFaceDataUrl(kind: 'bot' | 'offer', id: string, sha16: string): Promise<string | null> {
  const key = `${kind}:${id}:${sha16}`;
  const hit = cache.get(key);
  if (hit) return Promise.resolve(hit);
  const pending = inflight.get(key);
  if (pending) return pending;
  const req = kind === 'offer' ? { op: 'bot_face_get', stage: id, sha16 } : { op: 'bot_face_get', id, sha16 };
  const p = (async () => {
    await acquireFaceGetSlot();
    try {
      const res = await askCore<{ png_b64: string }>(req);
      if (!res?.png_b64) return null;
      const url = `data:image/png;base64,${res.png_b64}`;
      cacheSet(key, url);
      return url;
    } catch {
      return null;
    } finally {
      releaseFaceGetSlot();
      inflight.delete(key);
    }
  })();
  inflight.set(key, p);
  return p;
}

/** Loads a verified bot portrait or staged offer preview over the authenticated WebSocket. */
export function useFaceDataUrl(kind: 'bot' | 'offer' | null, id: string | undefined, sha256: string | undefined): string | null {
  const team = useTeamNow();
  const sha16 = sha256 && sha256.length >= 16 ? sha256.slice(0, 16) : '';
  const key = kind && id && sha16 ? `${kind}:${id}:${sha16}` : null;
  const [url, setUrl] = useState<string | null>(() => (key ? (cache.get(key) ?? null) : null));

  useEffect(() => {
    if (!key || !kind || !id || !sha16) {
      setUrl(null);
      return;
    }
    const cached = cache.get(key);
    if (cached) {
      setUrl(cached);
      return;
    }
    let alive = true;
    setUrl(null);
    void fetchFaceDataUrl(kind, id, sha16).then((next) => {
      if (alive && next) setUrl(next);
    });
    return () => {
      alive = false;
    };
  }, [key, kind, id, sha16, team.home]);

  return key ? (cache.get(key) ?? url) : null;
}

/** Uploads a portrait image file in 192 KiB chunks after a client-side 10 MiB size check. */
export async function uploadBotFace(core: CoreClient, botId: string, file: File): Promise<void> {
  if (file.size > MAX_FACE_BYTES) {
    throw new Error('portrait file exceeds 10 MiB');
  }
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (bytes.length > MAX_FACE_BYTES) {
    throw new Error('portrait file exceeds 10 MiB');
  }
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  const sha256 = [...new Uint8Array(digest)].map((x) => x.toString(16).padStart(2, '0')).join('');
  const upload = crypto.randomUUID();
  for (let offset = 0; ; offset += FACE_PIECE_BYTES) {
    const end = Math.min(offset + FACE_PIECE_BYTES, bytes.length);
    const last = end >= bytes.length;
    await core.request({
      op: 'bot_face_upload',
      id: botId,
      upload,
      offset,
      chunk_b64: encodeBase64(bytes.subarray(offset, end)),
      last,
      sha256,
    });
    if (last) break;
  }
}
