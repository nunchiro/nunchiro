// Authenticated WebSocket RPC helpers for bot portrait sidecars:
// - `useFaceDataUrl`: loads verified 256x256 PNGs as `data:image/png;base64,...` via `bot_face_get`
//   (compatible with both the Mac Tauri webview under `img-src 'self' data:` and paired browsers; from a linked Mac
//   through `remote`, checked against the hash that the bot's row names),
//   with an in-memory LRU cache keyed by `(kind, id, sha16)` or a linked picture's hash, in-flight deduplication (for a
//   linked Mac: of one connection), and a 2-slot concurrency cap so opening a large roster never saturates background WS jobs.
// - `uploadBotFace`: enforces the 10 MiB limit client-side before reading and uploads in 192 KiB
//   pieces (`bot_face_upload`, 256 KiB base64 per frame) to stay well under the 1 MiB WS cap.
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { askCore, useCoreOpened, useTeamNow } from '../lead/lead';
import { awayNow } from '../machines/fleet';

declare const __PORTRAIT_HASHES__: Record<string, string>;

export const MAX_FACE_BYTES = 10 * 1024 * 1024;
const FACE_PIECE_BYTES = 192 * 1024;
const MAX_CACHE_ENTRIES = 128;
const MAX_FACE_GET_CONCURRENCY = 2;
/** The core keeps no larger portrait (`face.rs` MAX_OUTPUT_BYTES). */
const MAX_FACE_PNG = 256 * 1024;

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

/** The bot of another Mac: `away` while that Mac does not answer. */
export type Linked = { machine: string; away: boolean };

/** The picture this window carries itself under that hash; loaded on use, because the unit tests cannot load a picture. */
const bundledFace = async (sha256: string) => (await import('./s01Avatars')).S01_AVATARS.find((a) => __PORTRAIT_HASHES__[a.slug] === sha256)?.src;

/** Another Mac answered: taken only when it is the very picture that the bot's row names. */
async function isFace(b64: string, sha256: string) {
  if (b64.length > Math.ceil(MAX_FACE_PNG / 3) * 4 || !/^[A-Za-z0-9+/]+={0,2}$/.test(b64)) return false;
  const png = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  if (png.length > MAX_FACE_PNG) return false; // up to two bytes more have the same length in base64
  const digest = await crypto.subtle.digest('SHA-256', png);
  return [...new Uint8Array(digest)].map((x) => x.toString(16).padStart(2, '0')).join('') === sha256;
}

/** The connection of each linked Mac as the rows last named it. `n` grows when the Mac goes away and when it comes back:
 *  a request belongs to one connection, so it is neither sent nor shared after that one ended. */
const lines = new Map<string, { away: boolean; n: number }>();
function lineOf({ machine, away }: Linked) {
  const last = lines.get(machine);
  if (last?.away === away) return last.n;
  const n = (last?.n ?? 0) + 1;
  lines.set(machine, { away, n });
  return n;
}

const keyOf = (kind: 'bot' | 'offer', id: string, sha256: string, linked?: Linked) => (linked ? `linked:${sha256}` : `${kind}:${id}:${sha256.slice(0, 16)}`);

/** Exported for its tests. */
export function fetchFaceDataUrl(kind: 'bot' | 'offer', id: string, sha256: string, linked?: Linked): Promise<string | null> {
  const sha16 = sha256.slice(0, 16);
  const key = keyOf(kind, id, sha256, linked);
  const hit = cache.get(key);
  if (hit) return Promise.resolve(hit);
  const line = linked && lineOf(linked);
  const from = linked ? `${key}:${line}:${linked.machine}` : key; // a finished picture is shared by its hash, a request is not
  const pending = inflight.get(from);
  if (pending) return pending;
  const req = { op: 'bot_face_get', ...(kind === 'offer' ? { stage: id } : { id }), sha16 };
  const p = (async () => {
    let slot = false;
    try {
      let url = linked && (await bundledFace(sha256));
      if (!url) {
        if (linked?.away) return null;
        await acquireFaceGetSlot();
        slot = true;
        const done = linked && cache.get(key); // another Mac sent it meanwhile
        if (done) return done;
        // The Mac went away while this waited: the rows say it, or the window's snapshot when the row is gone.
        if (linked && (lines.get(linked.machine)?.n !== line || awayNow(linked.machine))) return null;
        const res = await askCore<{ png_b64: string }>(linked ? { op: 'remote', machine: linked.machine, request: req } : req);
        if (!res?.png_b64 || (linked && !(await isFace(res.png_b64, sha256)))) return null;
        url = `data:image/png;base64,${res.png_b64}`;
      }
      cacheSet(key, url);
      return url;
    } catch {
      return null;
    } finally {
      if (slot) releaseFaceGetSlot();
      inflight.delete(from);
    }
  })();
  inflight.set(from, p);
  return p;
}

/** Loads a verified bot portrait or staged offer preview over the authenticated WebSocket. */
export function useFaceDataUrl(kind: 'bot' | 'offer' | null, id: string | undefined, sha256: string | undefined, linked?: Linked): string | null {
  const team = useTeamNow();
  const opened = useCoreOpened();
  const previous = useRef<{ key: string; opened: number } | null>(null);
  const { machine, away = false } = linked ?? {};
  const key = kind && id && sha256 && sha256.length >= 16 ? keyOf(kind, id, sha256, linked) : null;
  const kept = key && cache.get(key);
  // With its key: at the first drawing under another key the state is still the one of the bot before.
  const [got, setGot] = useState<{ key: string; url: string } | null>(kept ? { key, url: kept } : null);

  useEffect(() => {
    if (!key || !kind || !id || !sha256) return;
    const cached = cache.get(key);
    if (cached) {
      setGot({ key, url: cached });
      return;
    }
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const load = async (attempt: number) => {
      const next = await fetchFaceDataUrl(kind, id, sha256, machine === undefined ? undefined : { machine, away });
      if (!alive) return;
      if (next) setGot({ key, url: next });
      else if (machine === undefined && attempt < 3) timer = setTimeout(() => void load(attempt + 1), attempt * 500);
    };
    const reconnected = opened > 1 && previous.current?.key === key && previous.current.opened !== opened;
    previous.current = { key, opened };
    void load(reconnected ? 3 : 1);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [key, kind, id, sha256, machine, away, team.home, opened]);

  return kept || (key && got?.key === key ? got.url : null);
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
