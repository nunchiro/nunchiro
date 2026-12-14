// Read-only bridge to the desktop app's open macOS apps & windows list for `@` mentions.
// In plain web browser mode (outside Tauri) or on error, returns an empty list quietly with zero console noise.

export type OpenWindow = {
  windowId: number;
  title: string;
};

export type OpenApp = {
  bundleId: string;
  name: string;
  iconDataUrl?: string;
  windows: OpenWindow[];
};

type OpenAppsReply = {
  apps?: unknown;
};

const SAFE_PNG_DATA_URL = /^data:image\/png;base64,[A-Za-z0-9+/=]+$/;

export function isSafeIconDataUrl(value: unknown): value is string {
  return typeof value === 'string' && SAFE_PNG_DATA_URL.test(value);
}

function sanitizeText(raw: string): string {
  return raw.replace(/\p{C}+/gu, ' ').replace(/\s+/g, ' ').trim();
}

function normalizeWindow(raw: unknown): OpenWindow | null {
  if (!raw || typeof raw !== 'object') return null;
  const w = raw as Record<string, unknown>;
  if (typeof w.windowId !== 'number' || !Number.isFinite(w.windowId) || typeof w.title !== 'string') return null;
  const title = sanitizeText(w.title);
  return title ? { windowId: w.windowId, title } : null;
}

function normalizeApp(raw: unknown): OpenApp | null {
  if (!raw || typeof raw !== 'object') return null;
  const a = raw as Record<string, unknown>;
  if (typeof a.bundleId !== 'string' || typeof a.name !== 'string') return null;
  const name = sanitizeText(a.name);
  const bundleId = a.bundleId.trim();
  if (!name || !bundleId) return null;
  const windows = Array.isArray(a.windows) ? a.windows.map(normalizeWindow).filter((w): w is OpenWindow => w !== null) : [];
  return {
    bundleId,
    name,
    ...(isSafeIconDataUrl(a.iconDataUrl) ? { iconDataUrl: a.iconDataUrl } : {}),
    windows,
  };
}

/** Reads open GUI apps and their visible titled windows from Tauri; returns `[]` outside the desktop app. */
export async function listOpenApps(): Promise<OpenApp[]> {
  if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) return [];
  try {
    const { invoke } = await import('@tauri-apps/api/core');
    const reply = await invoke<OpenAppsReply | null>('list_open_apps');
    if (!reply || !Array.isArray(reply.apps)) return [];
    return reply.apps.map(normalizeApp).filter((a): a is OpenApp => a !== null);
  } catch {
    return [];
  }
}

/** Filters open apps and their windows by query; matching a window title keeps its parent app header row. */
export function filterOpenApps(apps: OpenApp[], query: string): OpenApp[] {
  const want = query.trim().toLowerCase();
  if (!want) return apps;
  const out: OpenApp[] = [];
  for (const app of apps) {
    const appMatch = app.name.toLowerCase().includes(want) || app.bundleId.toLowerCase().includes(want);
    const matchingWindows = app.windows.filter((w) => w.title.toLowerCase().includes(want));
    if (appMatch) {
      out.push(app);
    } else if (matchingWindows.length > 0) {
      out.push({ ...app, windows: matchingWindows });
    }
  }
  return out;
}
