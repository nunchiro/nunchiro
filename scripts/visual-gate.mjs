#!/usr/bin/env node
/**
 * Layer 1 mechanical visual gate harness.
 *
 * Reusable CLI and importable ESM module for:
 *  - Capturing 1440x900 @2x screenshots for locked mockups + 2-fixture live screens
 *  - Extracting and diffing computed-style + structural layout metrics
 *  - Generating a self-contained 3-panel HTML comparison board + metrics.json + Markdown summary
 */
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const DEFAULT_THEMES = ['warm-charcoal', 'stone-light'];
export const DEFAULT_FIXTURES = ['clean', 'stress'];
export const DEFAULT_VIEWPORT = { width: 1440, height: 900, deviceScaleFactor: 2 };
export const DEFAULT_OPTIONS = {
  deltaTolerancePx: 2,
  minHitTargetPx: 24,
  clipTolerancePx: 0.5,
  minTextContrast: 4.5,
};

const NUMERIC_LANDMARK_PROPS = [
  'fontSize',
  'lineHeight',
  'paddingTop',
  'paddingRight',
  'paddingBottom',
  'paddingLeft',
  'borderTopWidth',
  'borderRightWidth',
  'borderBottomWidth',
  'borderLeftWidth',
  'x',
  'y',
  'width',
  'height',
];

const DARK_THEME_NAMES = new Set(['warm-charcoal', 'dark', 'nunchiro-dark', 'graphite']);
const LIGHT_THEME_NAMES = new Set(['stone-light', 'light', 'nunchiro-light', 'stone']);

const USAGE = `Usage: node scripts/visual-gate.mjs [options]

Options:
  --out <dir>           Output directory (default: .scratch/visual-gates/<wave>)
  --wave <name>         Wave identifier for board and report filenames (default: default)
  --mockup <path>       Optional HTML mockup path to capture at 1440x900 @2x
  --live-url <url>      Optional live or preview URL to capture
  --board-only          Generate 3-panel HTML board + metrics.json + summary from existing captures
  --metrics <path>      Optional input metrics JSON for --board-only (default: <out>/metrics.json)
  --themes <list>       Comma-separated themes (default: warm-charcoal,stone-light)
  --fixtures <list>     Comma-separated fixtures (default: clean,stress)
  --screens <list>      Comma-separated screen names (default: main)
  --viewport <WxH>      Viewport size for captures (default: 1440x900)
  --strict              Exit with code 1 when mechanical Fix now failures > 0
  -h, --help            Show this usage message and exit 0
`;

// ---------------------------------------------------------------------------
// Safety guards & sanitization
// ---------------------------------------------------------------------------

function resolveReal(targetPath) {
  const resolved = path.resolve(targetPath);
  const nativeRealpath = fs.realpathSync.native || fs.realpathSync;
  const tail = [];
  let cur = resolved;
  while (true) {
    try {
      const real = nativeRealpath(cur);
      return tail.length ? path.join(real, ...tail.reverse()) : real;
    } catch {
      const parent = path.dirname(cur);
      if (parent === cur) return resolved;
      tail.push(path.basename(cur));
      cur = parent;
    }
  }
}

function expandLeadingTilde(rawPath, home) {
  if (rawPath === '~') return home;
  if (rawPath.startsWith('~/') || rawPath.startsWith('~\\')) {
    return path.join(home, rawPath.slice(2));
  }
  return rawPath;
}

function normalizeForFsCompare(p) {
  return process.platform === 'darwin' || process.platform === 'win32' ? p.toLowerCase() : p;
}

/**
 * Fails closed if NUNCHIRO_HOME points to the live $HOME/.nunchiro directory or inside it.
 */
export function assertSafeNunchiroHome(env = process.env, homeDir) {
  const raw = env?.NUNCHIRO_HOME;
  if (!raw || !String(raw).trim()) return;
  const rawStr = String(raw).trim();

  const homes = new Set();
  if (homeDir) homes.add(String(homeDir));
  if (env?.HOME) homes.add(String(env.HOME));
  try {
    const infoHome = os.userInfo().homedir;
    if (infoHome) homes.add(infoHome);
  } catch {
    // ignore if userInfo is unavailable
  }
  try {
    const osHome = os.homedir();
    if (osHome) homes.add(osHome);
  } catch {
    // ignore
  }

  const candidatePaths = new Set();
  if (rawStr === '~' || rawStr.startsWith('~/') || rawStr.startsWith('~\\')) {
    for (const h of homes) {
      candidatePaths.add(resolveReal(expandLeadingTilde(rawStr, h)));
    }
  } else {
    candidatePaths.add(resolveReal(rawStr));
  }

  for (const h of homes) {
    const liveRoot = resolveReal(path.join(h, '.nunchiro'));
    const liveCmp = normalizeForFsCompare(liveRoot);
    for (const candidate of candidatePaths) {
      const candCmp = normalizeForFsCompare(candidate);
      if (candCmp === liveCmp || candCmp.startsWith(liveCmp + path.sep)) {
        throw new Error(
          `visual-gate refused: NUNCHIRO_HOME (${candidate}) points to live ${liveRoot}; use an isolated temp home`,
        );
      }
    }
  }
}

function safeNum(value, fallback = 0) {
  const n = Number(value);
  return Number.isFinite(n) ? n : fallback;
}

export function escapeHtml(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

const SAFE_HEX_RE = /^#[0-9a-fA-F]{3,8}$/;
const SAFE_RGB_RE =
  /^rgba?\(\s*\d{1,3}(?:\.\d+)?(?:\s*,\s*|\s+)\d{1,3}(?:\.\d+)?(?:\s*,\s*|\s+)\d{1,3}(?:\.\d+)?(?:\s*[,/]\s*(?:\d*\.?\d+%?))?\s*\)$/;
const SAFE_COLOR_SRGB_RE =
  /^color\(\s*srgb\s+[+-]?\d*\.?\d+%?\s+[+-]?\d*\.?\d+%?\s+[+-]?\d*\.?\d+%?(?:\s*\/\s*\d*\.?\d+%?)?\s*\)$/i;
const SAFE_OKLCH_RE =
  /^oklch\(\s*\d*\.?\d+%?\s+\d*\.?\d+%?\s+(?:none|[+-]?\d*\.?\d+(?:deg|rad|grad|turn)?)(?:\s*\/\s*\d*\.?\d+%?)?\s*\)$/i;

export function sanitizeCssColor(value) {
  if (typeof value !== 'string') return 'transparent';
  const trimmed = value.trim();
  if (trimmed === 'transparent') return 'transparent';
  if (
    SAFE_HEX_RE.test(trimmed) ||
    SAFE_RGB_RE.test(trimmed) ||
    SAFE_COLOR_SRGB_RE.test(trimmed) ||
    SAFE_OKLCH_RE.test(trimmed)
  ) {
    return trimmed;
  }
  return 'transparent';
}

const SAFE_REL_PNG_RE = /^[A-Za-z0-9._-]+(?:\/[A-Za-z0-9._-]+)*\.png$/i;

export function sanitizeRelativeImagePath(value) {
  if (typeof value !== 'string') return '';
  if (/[\x00-\x1f\x7f%]/.test(value)) return '';
  const trimmed = value.trim();
  if (!trimmed) return '';
  if (trimmed.startsWith('/') || trimmed.includes('\\') || trimmed.includes(':')) return '';
  if (!SAFE_REL_PNG_RE.test(trimmed)) return '';
  const segments = trimmed.split('/');
  if (segments.some((seg) => seg === '.' || seg === '..')) return '';
  return trimmed;
}

function safeFileStem(name) {
  const cleaned = String(name || 'default')
    .replace(/\.{2,}/g, '-')
    .replace(/[^a-zA-Z0-9._-]+/g, '-')
    .replace(/^[.-]+|[.-]+$/g, '');
  if (!cleaned || cleaned === '.' || cleaned === '..') return 'default';
  return cleaned;
}

// ---------------------------------------------------------------------------
// Color math & WCAG 2.1 contrast
// ---------------------------------------------------------------------------

function clampByte(n) {
  return Math.max(0, Math.min(255, Math.round(n)));
}

function parseAlpha(token) {
  if (token === undefined) return 1;
  const v = token.endsWith('%') ? parseFloat(token) / 100 : parseFloat(token);
  if (Number.isNaN(v)) return NaN;
  return Math.max(0, Math.min(1, v));
}

function parseUnitChannel(token) {
  const v = token.endsWith('%') ? parseFloat(token) / 100 : parseFloat(token);
  if (Number.isNaN(v)) return NaN;
  return Math.max(0, Math.min(1, v));
}

function linearToSrgbByte(c) {
  const clamped = Math.max(0, Math.min(1, c));
  const encoded = clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * clamped ** (1 / 2.4) - 0.055;
  return Math.max(0, Math.min(255, encoded * 255));
}

export function parseColor(input) {
  if (!input || typeof input !== 'string') return null;
  const s = input.trim().toLowerCase();
  if (s === 'transparent') return { r: 0, g: 0, b: 0, a: 0 };

  if (s.startsWith('#')) {
    const hex = s.slice(1);
    if (hex.length === 3 || hex.length === 4) {
      const r = parseInt(hex[0] + hex[0], 16);
      const g = parseInt(hex[1] + hex[1], 16);
      const b = parseInt(hex[2] + hex[2], 16);
      const a = hex.length === 4 ? parseInt(hex[3] + hex[3], 16) / 255 : 1;
      if ([r, g, b].some(Number.isNaN) || Number.isNaN(a)) return null;
      return { r, g, b, a };
    }
    if (hex.length === 6 || hex.length === 8) {
      const r = parseInt(hex.slice(0, 2), 16);
      const g = parseInt(hex.slice(2, 4), 16);
      const b = parseInt(hex.slice(4, 6), 16);
      const a = hex.length === 8 ? parseInt(hex.slice(6, 8), 16) / 255 : 1;
      if ([r, g, b].some(Number.isNaN) || Number.isNaN(a)) return null;
      return { r, g, b, a };
    }
    return null;
  }

  const srgbMatch = s.match(
    /^color\(\s*srgb\s+([+-]?[0-9.]+%?)\s+([+-]?[0-9.]+%?)\s+([+-]?[0-9.]+%?)(?:\s*\/\s*([0-9.]+%?))?\s*\)$/,
  );
  if (srgbMatch) {
    const r = parseUnitChannel(srgbMatch[1]) * 255;
    const g = parseUnitChannel(srgbMatch[2]) * 255;
    const b = parseUnitChannel(srgbMatch[3]) * 255;
    const a = parseAlpha(srgbMatch[4]);
    if ([r, g, b, a].some(Number.isNaN)) return null;
    return { r, g, b, a };
  }

  const oklchMatch = s.match(
    /^oklch\(\s*([0-9.]+%?)\s+([0-9.]+%?)\s+(none|[+-]?[0-9.]+(?:deg|rad|grad|turn)?)(?:\s*\/\s*([0-9.]+%?))?\s*\)$/,
  );
  if (oklchMatch) {
    const L = oklchMatch[1].endsWith('%') ? parseFloat(oklchMatch[1]) / 100 : parseFloat(oklchMatch[1]);
    const C = oklchMatch[2].endsWith('%') ? (parseFloat(oklchMatch[2]) / 100) * 0.4 : parseFloat(oklchMatch[2]);
    let hRad = 0;
    if (oklchMatch[3] !== 'none') {
      const hTok = oklchMatch[3];
      if (hTok.endsWith('rad')) hRad = parseFloat(hTok);
      else if (hTok.endsWith('grad')) hRad = (parseFloat(hTok) * Math.PI) / 200;
      else if (hTok.endsWith('turn')) hRad = parseFloat(hTok) * 2 * Math.PI;
      else hRad = (parseFloat(hTok) * Math.PI) / 180;
    }
    const a = parseAlpha(oklchMatch[4]);
    if ([L, C, hRad, a].some(Number.isNaN)) return null;

    const aLab = C * Math.cos(hRad);
    const bLab = C * Math.sin(hRad);
    const l_ = L + 0.3963377774 * aLab + 0.2158037573 * bLab;
    const m_ = L - 0.1055613458 * aLab - 0.0638541728 * bLab;
    const s_ = L - 0.0894841775 * aLab - 1.291485548 * bLab;
    const l = l_ ** 3;
    const m = m_ ** 3;
    const sv = s_ ** 3;
    const rLin = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * sv;
    const gLin = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * sv;
    const bLin = -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * sv;
    return {
      r: linearToSrgbByte(rLin),
      g: linearToSrgbByte(gLin),
      b: linearToSrgbByte(bLin),
      a,
    };
  }

  const m = s.match(
    /^rgba?\(\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)(?:\s*[,/]\s*([0-9.]+%?))?\s*\)$/,
  );
  if (!m) return null;
  const r = clampByte(Number(m[1]));
  const g = clampByte(Number(m[2]));
  const b = clampByte(Number(m[3]));
  const a = parseAlpha(m[4]);
  if ([r, g, b, a].some(Number.isNaN)) return null;
  return { r, g, b, a };
}

export function compositeOver(fgInput, bgInput) {
  const fg = typeof fgInput === 'string' ? parseColor(fgInput) : fgInput;
  const bg = typeof bgInput === 'string' ? parseColor(bgInput) : bgInput;
  if (!fg) return null;
  const a = fg.a ?? 1;
  if (a >= 1 || !bg) return { r: fg.r, g: fg.g, b: fg.b, a: 1 };
  const bgA = bg.a ?? 1;
  const outA = a + bgA * (1 - a);
  if (outA <= 0) return { r: 0, g: 0, b: 0, a: 0 };
  return {
    r: (fg.r * a + bg.r * bgA * (1 - a)) / outA,
    g: (fg.g * a + bg.g * bgA * (1 - a)) / outA,
    b: (fg.b * a + bg.b * bgA * (1 - a)) / outA,
    a: outA,
  };
}

export function relativeLuminance(color) {
  const rgb = typeof color === 'string' ? parseColor(color) : color;
  if (!rgb) return null;
  const lin = [rgb.r, rgb.g, rgb.b].map((v) => {
    const c = v / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
}

export function contrastRatioRaw(c1, c2) {
  let l1;
  let l2;
  if (typeof c1 !== 'number' && typeof c2 !== 'number') {
    const fg = typeof c1 === 'string' ? parseColor(c1) : c1;
    const bg = typeof c2 === 'string' ? parseColor(c2) : c2;
    if (!fg || !bg) return null;
    const effectiveFg = (fg.a ?? 1) < 1 ? compositeOver(fg, bg) : fg;
    l1 = relativeLuminance(effectiveFg);
    l2 = relativeLuminance(bg);
  } else {
    l1 = typeof c1 === 'number' ? c1 : relativeLuminance(c1);
    l2 = typeof c2 === 'number' ? c2 : relativeLuminance(c2);
  }
  if (l1 === null || l2 === null) return null;
  const hi = Math.max(l1, l2);
  const lo = Math.min(l1, l2);
  return (hi + 0.05) / (lo + 0.05);
}

export function contrastRatio(c1, c2) {
  const raw = contrastRatioRaw(c1, c2);
  return raw === null ? null : round2(raw);
}

function round2(n) {
  return Math.round(n * 100) / 100;
}

function round4(n) {
  return Math.round(n * 10000) / 10000;
}

function parsePx(value) {
  if (typeof value === 'number' && Number.isFinite(value)) return round2(value);
  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (!trimmed || trimmed === 'normal' || trimmed === 'none' || trimmed === 'auto') return null;
    const n = parseFloat(trimmed);
    return Number.isFinite(n) ? round2(n) : null;
  }
  return null;
}

// ---------------------------------------------------------------------------
// Browser-injectable DOM collector + pure snapshot normalizer
// ---------------------------------------------------------------------------

/**
 * Self-contained browser evaluation function (pass to `page.evaluate(collectDomMetrics, config)`).
 */
export function collectDomMetrics(config = {}) {
  const describe = (el) => {
    if (!el || !el.tagName) return 'unknown';
    const tag = el.tagName.toLowerCase();
    const id = el.id ? `#${el.id}` : '';
    const cls =
      typeof el.className === 'string' && el.className.trim()
        ? `.${el.className.trim().split(/\s+/).slice(0, 2).join('.')}`
        : '';
    const role = el.getAttribute && el.getAttribute('role') ? `[role="${el.getAttribute('role')}"]` : '';
    return `${tag}${id}${cls}${role}`;
  };

  const resolveTokenColor = (tokenName) => {
    const probe = document.createElement('span');
    probe.style.position = 'absolute';
    probe.style.visibility = 'hidden';
    probe.style.pointerEvents = 'none';
    probe.style.backgroundColor = `var(${tokenName})`;
    document.body.appendChild(probe);
    const val = getComputedStyle(probe).backgroundColor;
    probe.remove();
    const raw = getComputedStyle(document.documentElement).getPropertyValue(tokenName).trim();
    return raw ? val || raw : '';
  };

  const surfaces = {
    page: resolveTokenColor('--page'),
    panel: resolveTokenColor('--panel'),
    raised: resolveTokenColor('--raised'),
    text: resolveTokenColor('--text'),
    muted: resolveTokenColor('--muted'),
  };

  // A resize handle (role="separator") may reach past its sidebar's edge on purpose, so the drag zone sits on the border.
  // When nothing else passes the right edge, the container does not overflow.
  const onlySeparatorsOverhang = (el) => {
    if (typeof el.getBoundingClientRect !== 'function' || typeof el.querySelectorAll !== 'function') return false;
    const edge = el.getBoundingClientRect().left + el.clientWidth + 0.5;
    let handle = false;
    for (const d of el.querySelectorAll('*')) {
      const r = d.getBoundingClientRect?.();
      if (!r || r.width <= 0 || r.right <= edge) continue;
      if (typeof d.closest === 'function' && d.closest('[role="separator"]')) handle = true;
      else return false;
    }
    return handle;
  };

  const root = document.documentElement;
  const containers = [];
  for (const sel of config.overflowSelectors || ['body', 'main', 'aside', '.pane', '.composer']) {
    for (const el of document.querySelectorAll(sel)) {
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden') continue;
      if (el.clientWidth > 0 && el.scrollWidth > el.clientWidth) {
        if (onlySeparatorsOverhang(el)) continue;
        containers.push({
          selector: describe(el),
          scrollWidth: Math.round(el.scrollWidth),
          clientWidth: Math.round(el.clientWidth),
        });
      }
    }
  }

  const clipping = [];
  const interactiveSelector =
    'button, a[href], input, select, textarea, [role="button"], [role="menuitem"], [role="tab"]';
  const hiddenAncestors = [...document.querySelectorAll('*')].filter((el) => {
    const cs = getComputedStyle(el);
    if (cs.display === 'none' || cs.visibility === 'hidden') return false;
    return (
      cs.overflow === 'hidden' ||
      cs.overflow === 'clip' ||
      cs.overflowX === 'hidden' ||
      cs.overflowY === 'hidden' ||
      cs.overflowX === 'clip' ||
      cs.overflowY === 'clip'
    );
  });

  for (const anc of hiddenAncestors) {
    const ar = anc.getBoundingClientRect();
    if (ar.width <= 0 || ar.height <= 0) continue;
    const acs = getComputedStyle(anc);
    const checkX = acs.overflowX === 'hidden' || acs.overflowX === 'clip';
    const checkY = acs.overflowY === 'hidden' || acs.overflowY === 'clip';
    if (!checkX && !checkY) continue;
    const innerTop = ar.top + (parseFloat(acs.borderTopWidth) || 0);
    const innerBottom = ar.bottom - (parseFloat(acs.borderBottomWidth) || 0);
    const innerLeft = ar.left + (parseFloat(acs.borderLeftWidth) || 0);
    const innerRight = ar.right - (parseFloat(acs.borderRightWidth) || 0);

    for (const child of anc.querySelectorAll(interactiveSelector)) {
      const ccs = getComputedStyle(child);
      if (ccs.display === 'none' || ccs.visibility === 'hidden') continue;
      const cr = child.getBoundingClientRect();
      if (cr.width <= 0 || cr.height <= 0) continue;
      // A row past the fold of a scroller between the child and this ancestor is scrolled, not clipped, on that axis.
      let scrollsX = false;
      let scrollsY = false;
      for (let p = child.parentElement; p && p !== anc; p = p.parentElement) {
        const pcs = getComputedStyle(p);
        if (pcs.overflowX === 'auto' || pcs.overflowX === 'scroll') scrollsX = true;
        if (pcs.overflowY === 'auto' || pcs.overflowY === 'scroll') scrollsY = true;
      }
      const clippedX = checkX && !scrollsX && (cr.left < innerLeft - 0.5 || cr.right > innerRight + 0.5);
      const clippedY = checkY && !scrollsY && (cr.top < innerTop - 0.5 || cr.bottom > innerBottom + 0.5);
      if (clippedX || clippedY) {
        clipping.push({
          ancestor: describe(anc),
          child: describe(child),
          overflowX: acs.overflowX,
          overflowY: acs.overflowY,
          innerTop: Math.round(innerTop * 100) / 100,
          innerBottom: Math.round(innerBottom * 100) / 100,
          innerLeft: Math.round(innerLeft * 100) / 100,
          innerRight: Math.round(innerRight * 100) / 100,
          top: Math.round(cr.top * 100) / 100,
          bottom: Math.round(cr.bottom * 100) / 100,
          left: Math.round(cr.left * 100) / 100,
          right: Math.round(cr.right * 100) / 100,
        });
      }
    }
  }

  const fixedLeaks = [];
  const popoverSelector =
    config.popoverSelector || '[role="menu"], [role="listbox"], [role="dialog"], .popover, .menu, [data-popover]';
  for (const pop of document.querySelectorAll(popoverSelector)) {
    const pcs = getComputedStyle(pop);
    if (pcs.display === 'none' || pcs.visibility === 'hidden') continue;
    for (const desc of pop.querySelectorAll('*')) {
      const dcs = getComputedStyle(desc);
      if (dcs.display === 'none' || dcs.visibility === 'hidden') continue;
      if (dcs.position === 'fixed') {
        fixedLeaks.push({
          container: describe(pop),
          element: describe(desc),
          position: dcs.position,
        });
      }
    }
  }

  const hitTargets = [];
  for (const ctrl of document.querySelectorAll(interactiveSelector)) {
    const cs = getComputedStyle(ctrl);
    if (cs.display === 'none' || cs.visibility === 'hidden') continue;
    const tag = (ctrl.tagName || '').toLowerCase();
    // WCAG 2.5.8 exempt controls: inline text links and native checkbox/radio inputs
    if (tag === 'a' && cs.display === 'inline') continue;
    if (tag === 'input') {
      const inputType = String(ctrl.getAttribute?.('type') || ctrl.type || '').toLowerCase();
      if (inputType === 'checkbox' || inputType === 'radio') continue;
    }
    const rect = ctrl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) continue;
    // A small glyph may answer the pointer over a larger ::before/::after box (WCAG 2.5.8 is about the target, not the
    // glyph). Counted only when the control is that box's containing block (positioned) and the box is absolute.
    let hitW = rect.width;
    let hitH = rect.height;
    if (cs.position && cs.position !== 'static') {
      for (const pseudo of ['::before', '::after']) {
        const ps = getComputedStyle(ctrl, pseudo);
        if (!ps || ps === cs || ps.position !== 'absolute' || !ps.content || ps.content === 'none' || ps.content === 'normal') continue;
        const pw = parseFloat(ps.width);
        const ph = parseFloat(ps.height);
        if (Number.isFinite(pw)) hitW = Math.max(hitW, pw);
        if (Number.isFinite(ph)) hitH = Math.max(hitH, ph);
      }
    }
    hitTargets.push({
      selector: describe(ctrl),
      width: Math.round(hitW * 100) / 100,
      height: Math.round(hitH * 100) / 100,
    });
  }

  const defaultLandmarks = [
    { name: 'sidebar', selector: 'aside, .sidebar, .pane' },
    { name: 'main', selector: 'main, .main, .chat' },
    { name: 'composer', selector: '.composer, [data-composer], form textarea' },
    { name: 'header', selector: 'header, .topbar, .titlebar' },
  ];
  const landmarkSpecs = Array.isArray(config.landmarks) && config.landmarks.length ? config.landmarks : defaultLandmarks;
  const landmarks = [];
  for (const spec of landmarkSpecs) {
    const el = document.querySelector(spec.selector);
    if (!el) continue;
    const cs = getComputedStyle(el);
    const rect = el.getBoundingClientRect();
    landmarks.push({
      name: spec.name,
      selector: spec.selector,
      fontSize: parseFloat(cs.fontSize) || 0,
      lineHeight:
        cs.lineHeight === 'normal'
          ? null
          : Number.isFinite(parseFloat(cs.lineHeight))
            ? parseFloat(cs.lineHeight)
            : null,
      paddingTop: parseFloat(cs.paddingTop) || 0,
      paddingRight: parseFloat(cs.paddingRight) || 0,
      paddingBottom: parseFloat(cs.paddingBottom) || 0,
      paddingLeft: parseFloat(cs.paddingLeft) || 0,
      borderTopWidth: parseFloat(cs.borderTopWidth) || 0,
      borderRightWidth: parseFloat(cs.borderRightWidth) || 0,
      borderBottomWidth: parseFloat(cs.borderBottomWidth) || 0,
      borderLeftWidth: parseFloat(cs.borderLeftWidth) || 0,
      x: Math.round(rect.x * 100) / 100,
      y: Math.round(rect.y * 100) / 100,
      width: Math.round(rect.width * 100) / 100,
      height: Math.round(rect.height * 100) / 100,
      fontWeight: cs.fontWeight,
      backgroundColor: cs.backgroundColor,
      color: cs.color,
      borderColor: cs.borderTopColor || cs.borderColor,
    });
  }

  return {
    screen: config.screen || 'main',
    theme: config.theme || (matchMedia('(prefers-color-scheme: dark)').matches ? 'warm-charcoal' : 'stone-light'),
    fixture: config.fixture || 'clean',
    viewport: {
      width: window.innerWidth,
      height: window.innerHeight,
      deviceScaleFactor: window.devicePixelRatio || 1,
    },
    surfaces,
    overflow: {
      scrollWidth: Math.round(root.scrollWidth),
      clientWidth: Math.round(root.clientWidth),
      containers,
    },
    clipping,
    fixedLeaks,
    hitTargets,
    landmarks,
  };
}

function normalizeLandmark(raw) {
  const out = {
    name: String(raw?.name || raw?.selector || 'landmark'),
    selector: String(raw?.selector || raw?.name || ''),
    fontWeight: raw?.fontWeight != null ? String(raw.fontWeight) : undefined,
    backgroundColor: raw?.backgroundColor ? String(raw.backgroundColor) : '',
    color: raw?.color ? String(raw.color) : '',
    borderColor: raw?.borderColor ? String(raw.borderColor) : '',
  };
  for (const prop of NUMERIC_LANDMARK_PROPS) {
    if (raw && raw[prop] !== undefined && raw[prop] !== null) {
      const parsed = parsePx(raw[prop]);
      if (parsed !== null) out[prop] = parsed;
    }
  }
  return out;
}

function normalizeSnapshot(raw, overrides = {}) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const surfaces = src.surfaces || {};
  const overflow = src.overflow || {};
  return {
    screen: String(overrides.screen || src.screen || 'main'),
    theme: String(overrides.theme || src.theme || 'warm-charcoal'),
    fixture: String(overrides.fixture || src.fixture || 'clean'),
    viewport: {
      width: Number(src.viewport?.width ?? DEFAULT_VIEWPORT.width),
      height: Number(src.viewport?.height ?? DEFAULT_VIEWPORT.height),
      deviceScaleFactor: Number(src.viewport?.deviceScaleFactor ?? DEFAULT_VIEWPORT.deviceScaleFactor),
    },
    surfaces: {
      page: String(surfaces.page || surfaces['--page'] || ''),
      panel: String(surfaces.panel || surfaces['--panel'] || ''),
      raised: String(surfaces.raised || surfaces['--raised'] || ''),
      text: String(surfaces.text || surfaces['--text'] || ''),
      muted: String(surfaces.muted || surfaces['--muted'] || ''),
    },
    overflow: {
      scrollWidth: Number(overflow.scrollWidth ?? 0),
      clientWidth: Number(overflow.clientWidth ?? 0),
      containers: Array.isArray(overflow.containers)
        ? overflow.containers.map((c) => ({
            selector: String(c.selector || 'container'),
            scrollWidth: Number(c.scrollWidth ?? 0),
            clientWidth: Number(c.clientWidth ?? 0),
          }))
        : [],
    },
    clipping: Array.isArray(src.clipping) ? src.clipping.map((c) => ({ ...c })) : [],
    fixedLeaks: Array.isArray(src.fixedLeaks) ? src.fixedLeaks.map((f) => ({ ...f })) : [],
    hitTargets: Array.isArray(src.hitTargets)
      ? src.hitTargets.map((t) => ({
          selector: String(t.selector || 'control'),
          width: Number(t.width ?? 0),
          height: Number(t.height ?? 0),
        }))
      : [],
    landmarks: Array.isArray(src.landmarks) ? src.landmarks.map(normalizeLandmark) : [],
  };
}

/**
 * Extracts normalized metrics from either a Playwright Page/Frame (async) or a raw snapshot object (sync).
 */
export function extractMetrics(source, options = {}) {
  if (source && typeof source.evaluate === 'function') {
    return source.evaluate(collectDomMetrics, options).then((raw) => normalizeSnapshot(raw, options));
  }
  return normalizeSnapshot(source, options);
}

// ---------------------------------------------------------------------------
// Computed-style & structural diff engine
// ---------------------------------------------------------------------------

function evaluateSurfaces(snapshot, opts, findings) {
  const s = snapshot.surfaces || {};
  const pageLum = relativeLuminance(s.page);
  const panelLum = relativeLuminance(s.panel);
  const raisedLum = relativeLuminance(s.raised);
  const textLum = relativeLuminance(s.text);
  const mutedLum = relativeLuminance(s.muted);

  const rawContrasts = {
    pageVsPanel: contrastRatioRaw(s.page, s.panel),
    panelVsRaised: contrastRatioRaw(s.panel, s.raised),
    pageVsRaised: contrastRatioRaw(s.page, s.raised),
    textOnPanel: contrastRatioRaw(s.text, s.panel),
    mutedOnPanel: contrastRatioRaw(s.muted, s.panel),
    textOnRaised: contrastRatioRaw(s.text, s.raised),
  };

  const contrasts = {
    pageVsPanel: rawContrasts.pageVsPanel !== null ? round2(rawContrasts.pageVsPanel) : null,
    panelVsRaised: rawContrasts.panelVsRaised !== null ? round2(rawContrasts.panelVsRaised) : null,
    pageVsRaised: rawContrasts.pageVsRaised !== null ? round2(rawContrasts.pageVsRaised) : null,
    textOnPanel: rawContrasts.textOnPanel !== null ? round2(rawContrasts.textOnPanel) : null,
    mutedOnPanel: rawContrasts.mutedOnPanel !== null ? round2(rawContrasts.mutedOnPanel) : null,
    textOnRaised: rawContrasts.textOnRaised !== null ? round2(rawContrasts.textOnRaised) : null,
  };

  let status = 'PASS';
  let inverted = false;
  let orderValid = true;
  const reasons = [];

  if (pageLum === null || panelLum === null || raisedLum === null) {
    status = 'WARN';
    orderValid = false;
    reasons.push('missing one or more 3-tier surface tokens (--page, --panel, --raised)');
    findings.push({
      id: 'surfaces-missing',
      category: 'surface-tokens',
      severity: 'WARN',
      bucket: 'Follow-up',
      landmark: 'surfaces',
      message: 'Missing 3-tier surface token(s) (--page / --panel / --raised)',
      detail: { page: s.page, panel: s.panel, raised: s.raised },
    });
  } else {
    const eps = 1e-6;
    const step1 = panelLum - pageLum;
    const step2 = raisedLum - panelLum;

    if (step1 < -eps || step2 < -eps) {
      status = 'FAIL';
      inverted = true;
      orderValid = false;
      const parts = [];
      if (step1 < -eps) parts.push(`--panel (${round4(panelLum)}) is darker than --page (${round4(pageLum)})`);
      if (step2 < -eps) parts.push(`--raised (${round4(raisedLum)}) is darker than --panel (${round4(panelLum)})`);
      const msg = `3-tier surface inversion: ${parts.join('; ')}`;
      reasons.push(msg);
      findings.push({
        id: 'surfaces-tier-inversion',
        category: 'tier-inversion',
        severity: 'FAIL',
        bucket: 'Fix now',
        landmark: 'surfaces',
        message: msg,
        detail: {
          page: { color: s.page, luminance: round4(pageLum) },
          panel: { color: s.panel, luminance: round4(panelLum) },
          raised: { color: s.raised, luminance: round4(raisedLum) },
        },
      });
    } else if (Math.abs(step1) <= eps || Math.abs(step2) <= eps) {
      status = 'WARN';
      orderValid = false;
      const msg = '3-tier surface step collapsed (adjacent tiers share identical luminance)';
      reasons.push(msg);
      findings.push({
        id: 'surfaces-tier-collapsed',
        category: 'tier-collapsed',
        severity: 'WARN',
        bucket: 'Follow-up',
        landmark: 'surfaces',
        message: msg,
        detail: {
          page: { color: s.page, luminance: round4(pageLum) },
          panel: { color: s.panel, luminance: round4(panelLum) },
          raised: { color: s.raised, luminance: round4(raisedLum) },
        },
      });
    }

    const themeKey = String(snapshot.theme || '').toLowerCase();
    if (DARK_THEME_NAMES.has(themeKey) && pageLum > 0.5) {
      status = 'FAIL';
      orderValid = false;
      const msg = `Dark theme "${snapshot.theme}" rendered with light --page luminance (${round4(pageLum)})`;
      reasons.push(msg);
      findings.push({
        id: 'theme-polarity-dark',
        category: 'theme-polarity',
        severity: 'FAIL',
        bucket: 'Fix now',
        landmark: 'surfaces',
        message: msg,
        detail: { theme: snapshot.theme, pageLuminance: round4(pageLum) },
      });
    } else if (LIGHT_THEME_NAMES.has(themeKey) && pageLum < 0.5) {
      status = 'FAIL';
      orderValid = false;
      const msg = `Light theme "${snapshot.theme}" rendered with dark --page luminance (${round4(pageLum)})`;
      reasons.push(msg);
      findings.push({
        id: 'theme-polarity-light',
        category: 'theme-polarity',
        severity: 'FAIL',
        bucket: 'Fix now',
        landmark: 'surfaces',
        message: msg,
        detail: { theme: snapshot.theme, pageLuminance: round4(pageLum) },
      });
    }
  }

  for (const [label, rawRatio, roundedRatio] of [
    ['--text on --panel', rawContrasts.textOnPanel, contrasts.textOnPanel],
    ['--muted on --panel', rawContrasts.mutedOnPanel, contrasts.mutedOnPanel],
    ['--text on --raised', rawContrasts.textOnRaised, contrasts.textOnRaised],
  ]) {
    if (rawRatio !== null && rawRatio < opts.minTextContrast) {
      status = 'FAIL';
      const msg = `${label} contrast ${roundedRatio}:1 is below ${opts.minTextContrast}:1 WCAG AA`;
      reasons.push(msg);
      findings.push({
        id: `contrast-${label.replace(/[^a-z0-9]+/gi, '-')}`,
        category: 'text-contrast',
        severity: 'FAIL',
        bucket: 'Fix now',
        landmark: 'surfaces',
        message: msg,
        detail: { ratio: roundedRatio, rawRatio: round4(rawRatio), minTextContrast: opts.minTextContrast },
      });
    }
  }

  return {
    page: { color: s.page, luminance: pageLum !== null ? round4(pageLum) : null },
    panel: { color: s.panel, luminance: panelLum !== null ? round4(panelLum) : null },
    raised: { color: s.raised, luminance: raisedLum !== null ? round4(raisedLum) : null },
    text: { color: s.text, luminance: textLum !== null ? round4(textLum) : null },
    muted: { color: s.muted, luminance: mutedLum !== null ? round4(mutedLum) : null },
    contrasts,
    orderValid,
    inverted,
    status,
    reason: reasons.length ? reasons.join('; ') : 'L(--page) < L(--panel) < L(--raised)',
  };
}

function evaluateOverflow(snapshot, findings) {
  const violations = [];
  const rootDelta = round2((snapshot.overflow?.scrollWidth ?? 0) - (snapshot.overflow?.clientWidth ?? 0));
  if (rootDelta > 0) {
    const v = {
      selector: 'document.documentElement',
      scrollWidth: snapshot.overflow.scrollWidth,
      clientWidth: snapshot.overflow.clientWidth,
      overflowPx: rootDelta,
    };
    violations.push(v);
    findings.push({
      id: 'overflow-root',
      category: 'horizontal-overflow',
      severity: 'FAIL',
      bucket: 'Fix now',
      landmark: 'document.documentElement',
      message: `Horizontal overflow of ${rootDelta}px (scrollWidth ${v.scrollWidth} > clientWidth ${v.clientWidth})`,
      detail: v,
    });
  }
  for (const c of snapshot.overflow?.containers || []) {
    const delta = round2((c.scrollWidth ?? 0) - (c.clientWidth ?? 0));
    if (delta > 0) {
      const v = {
        selector: c.selector,
        scrollWidth: c.scrollWidth,
        clientWidth: c.clientWidth,
        overflowPx: delta,
      };
      violations.push(v);
      findings.push({
        id: `overflow-${violations.length}`,
        category: 'horizontal-overflow',
        severity: 'FAIL',
        bucket: 'Fix now',
        landmark: c.selector,
        message: `Container "${c.selector}" horizontal overflow of ${delta}px`,
        detail: v,
      });
    }
  }
  return {
    scrollWidth: snapshot.overflow?.scrollWidth ?? 0,
    clientWidth: snapshot.overflow?.clientWidth ?? 0,
    overflowPx: Math.max(0, rootDelta),
    status: violations.length ? 'FAIL' : 'PASS',
    violations,
  };
}

function evaluateClipping(snapshot, opts, findings) {
  const violations = [];
  const tol = opts.clipTolerancePx;
  for (const entry of snapshot.clipping || []) {
    const innerTop =
      entry.innerTop ?? (entry.ancestorRect ? entry.ancestorRect.top + (entry.ancestorBorder?.top || 0) : null);
    const innerBottom =
      entry.innerBottom ?? (entry.ancestorRect ? entry.ancestorRect.bottom - (entry.ancestorBorder?.bottom || 0) : null);
    const innerLeft =
      entry.innerLeft ?? (entry.ancestorRect ? entry.ancestorRect.left + (entry.ancestorBorder?.left || 0) : null);
    const innerRight =
      entry.innerRight ?? (entry.ancestorRect ? entry.ancestorRect.right - (entry.ancestorBorder?.right || 0) : null);

    const top = entry.top ?? entry.childRect?.top ?? null;
    const bottom = entry.bottom ?? entry.childRect?.bottom ?? null;
    const left = entry.left ?? entry.childRect?.left ?? null;
    const right = entry.right ?? entry.childRect?.right ?? null;

    const checkX =
      entry.overflowX !== undefined ? entry.overflowX === 'hidden' || entry.overflowX === 'clip' : true;
    const checkY =
      entry.overflowY !== undefined ? entry.overflowY === 'hidden' || entry.overflowY === 'clip' : true;

    const clippedTopPx = checkY && innerTop !== null && top !== null ? round2(Math.max(0, innerTop - top)) : 0;
    const clippedBottomPx = checkY && innerBottom !== null && bottom !== null ? round2(Math.max(0, bottom - innerBottom)) : 0;
    const clippedLeftPx = checkX && innerLeft !== null && left !== null ? round2(Math.max(0, innerLeft - left)) : 0;
    const clippedRightPx = checkX && innerRight !== null && right !== null ? round2(Math.max(0, right - innerRight)) : 0;

    if (
      clippedTopPx > tol ||
      clippedBottomPx > tol ||
      clippedLeftPx > tol ||
      clippedRightPx > tol
    ) {
      const v = {
        ancestor: String(entry.ancestor || 'overflow-hidden-ancestor'),
        child: String(entry.child || 'child'),
        clippedTopPx,
        clippedBottomPx,
        clippedLeftPx,
        clippedRightPx,
      };
      violations.push(v);
      const edges = [
        clippedTopPx > tol ? `top=${clippedTopPx}px` : '',
        clippedBottomPx > tol ? `bottom=${clippedBottomPx}px` : '',
        clippedLeftPx > tol ? `left=${clippedLeftPx}px` : '',
        clippedRightPx > tol ? `right=${clippedRightPx}px` : '',
      ].filter(Boolean);
      findings.push({
        id: `clip-${violations.length}`,
        category: 'inner-box-clipping',
        severity: 'FAIL',
        bucket: 'Fix now',
        landmark: v.child,
        message: `"${v.child}" clipped inside "${v.ancestor}" (${edges.join(', ')})`,
        detail: v,
      });
    }
  }
  return {
    status: violations.length ? 'FAIL' : 'PASS',
    violations,
  };
}

function evaluateFixedLeaks(snapshot, findings) {
  const violations = [];
  for (const leak of snapshot.fixedLeaks || []) {
    const pos = String(leak.position || 'fixed').toLowerCase();
    if (pos !== 'fixed') continue;
    const v = {
      container: String(leak.container || 'popover'),
      element: String(leak.element || 'element'),
      position: pos,
    };
    violations.push(v);
    findings.push({
      id: `fixed-leak-${violations.length}`,
      category: 'fixed-position-leak',
      severity: 'FAIL',
      bucket: 'Fix now',
      landmark: v.element,
      message: `position: fixed leak on "${v.element}" inside "${v.container}"`,
      detail: v,
    });
  }
  return {
    status: violations.length ? 'FAIL' : 'PASS',
    violations,
  };
}

function evaluateHitTargets(snapshot, opts, findings) {
  const minPx = opts.minHitTargetPx;
  const violations = [];
  for (const target of snapshot.hitTargets || []) {
    const w = round2(target.width);
    const h = round2(target.height);
    if (w < minPx || h < minPx) {
      const v = { selector: target.selector, width: w, height: h, minPx };
      violations.push(v);
      findings.push({
        id: `hit-target-${violations.length}`,
        category: 'hit-target-min',
        severity: 'FAIL',
        bucket: 'Fix now',
        landmark: target.selector,
        message: `Interactive control "${target.selector}" is ${w}x${h}px (below ${minPx}px minimum)`,
        detail: v,
      });
    }
  }
  return {
    minPx,
    checked: (snapshot.hitTargets || []).length,
    status: violations.length ? 'FAIL' : 'PASS',
    violations,
  };
}

function evaluateLandmarks(target, baseline, opts, findings) {
  const tol = opts.deltaTolerancePx;
  const baseByKey = new Map();
  for (const b of baseline?.landmarks || []) {
    baseByKey.set(b.name, b);
    if (b.selector && !baseByKey.has(b.selector)) baseByKey.set(b.selector, b);
  }

  const results = [];
  const matchedBaselines = new Set();
  for (const lm of target.landmarks || []) {
    const base = baseByKey.get(lm.name) || baseByKey.get(lm.selector) || null;
    if (base) matchedBaselines.add(base);
    const deltas = [];
    let lmStatus = 'PASS';

    for (const prop of NUMERIC_LANDMARK_PROPS) {
      const actual = lm[prop];
      if (actual === undefined) continue;
      if (base && base[prop] !== undefined) {
        const deltaPx = round2(actual - base[prop]);
        const fail = Math.abs(deltaPx) > tol;
        const propStatus = fail ? 'FAIL' : 'PASS';
        if (fail) {
          lmStatus = 'FAIL';
          findings.push({
            id: `delta-${lm.name}-${prop}`,
            category: 'style-delta',
            severity: 'FAIL',
            bucket: 'Fix now',
            landmark: lm.name,
            message: `${lm.name}.${prop} delta ${deltaPx > 0 ? '+' : ''}${deltaPx}px (${actual}px vs ${base[prop]}px, limit +/-${tol}px)`,
            detail: { landmark: lm.name, property: prop, actual, baseline: base[prop], deltaPx, tolerancePx: tol },
          });
        }
        deltas.push({ property: prop, baseline: base[prop], actual, deltaPx, status: propStatus });
      } else {
        deltas.push({ property: prop, baseline: null, actual, deltaPx: null, status: 'PASS' });
      }
    }

    results.push({
      name: lm.name,
      selector: lm.selector,
      status: lmStatus,
      deltas,
      colors: {
        backgroundColor: lm.backgroundColor || '',
        color: lm.color || '',
        borderColor: lm.borderColor || '',
      },
    });
  }

  for (const b of baseline?.landmarks || []) {
    if (matchedBaselines.has(b)) continue;
    findings.push({
      id: `missing-landmark-${b.name}`,
      category: 'missing-landmark',
      severity: 'FAIL',
      bucket: 'Fix now',
      landmark: b.name,
      message: `Baseline landmark "${b.name}" (${b.selector}) is missing from live screen`,
      detail: { landmark: b.name, selector: b.selector },
    });
    results.push({
      name: b.name,
      selector: b.selector,
      status: 'FAIL',
      missing: true,
      deltas: [],
      colors: {
        backgroundColor: '',
        color: '',
        borderColor: '',
      },
    });
  }

  return results;
}

/**
 * Pure computed-style and mechanical structural diff between a target snapshot and an optional mockup baseline.
 */
export function diffMetrics(targetInput, baselineInput = null, options = {}) {
  const opts = { ...DEFAULT_OPTIONS, ...options };
  const target = normalizeSnapshot(targetInput);
  const baseline = baselineInput ? normalizeSnapshot(baselineInput) : null;
  const findings = [];

  const surfaces = evaluateSurfaces(target, opts, findings);
  const overflow = evaluateOverflow(target, findings);
  const clipping = evaluateClipping(target, opts, findings);
  const fixedLeaks = evaluateFixedLeaks(target, findings);
  const hitTargets = evaluateHitTargets(target, opts, findings);
  const landmarks = evaluateLandmarks(target, baseline, opts, findings);

  const fixNowCount = findings.filter((f) => f.severity === 'FAIL').length;
  const warnCount = findings.filter((f) => f.severity === 'WARN').length;
  const checks = [surfaces.status, overflow.status, clipping.status, fixedLeaks.status, hitTargets.status];
  const passCount = checks.filter((s) => s === 'PASS').length + landmarks.filter((l) => l.status === 'PASS').length;
  const verdict = fixNowCount > 0 ? 'FAIL' : warnCount > 0 ? 'WARN' : 'PASS';

  return {
    verdict,
    fixNowCount,
    warnCount,
    passCount,
    screen: target.screen,
    theme: target.theme,
    fixture: target.fixture,
    viewport: target.viewport,
    deltaTolerancePx: opts.deltaTolerancePx,
    surfaces,
    overflow,
    clipping,
    fixedLeaks,
    hitTargets,
    landmarks,
    findings,
  };
}

// ---------------------------------------------------------------------------
// Markdown summary formatter
// ---------------------------------------------------------------------------

export function formatMarkdownSummary(report) {
  const results = Array.isArray(report?.results)
    ? report.results
    : (report?.panels || []).flatMap((p) => [p.clean, p.stress, p.baselineDiff].filter(Boolean));
  const fixNow = results.reduce((acc, r) => acc + safeNum(r.fixNowCount), 0);
  const warns = results.reduce((acc, r) => acc + safeNum(r.warnCount), 0);
  const headerVerdict = fixNow > 0 ? `FIX_NOW (Fix now: ${fixNow})` : warns > 0 ? `WARN (Warnings: ${warns})` : 'PASS';
  const wave = report?.wave || 'default';

  const lines = [
    `# Visual Craft Gate Summary — ${wave}`,
    '',
    `**Verdict:** \`${headerVerdict}\``,
    '',
    '| Screen | Theme | Fixture | Check / Landmark | Measured | Baseline / Limit | Delta | Status |',
    '| --- | --- | --- | --- | --- | --- | --- | --- |',
  ];

  const esc = (v) => String(v ?? '').replaceAll('|', '\\|').replaceAll('\n', ' ');

  for (const r of results) {
    lines.push(
      `| ${esc(r.screen)} | ${esc(r.theme)} | ${esc(r.fixture)} | 3-tier surfaces | ${esc(r.surfaces.page.color)} / ${esc(r.surfaces.panel.color)} / ${esc(r.surfaces.raised.color)} | L(page) < L(panel) < L(raised) | ${esc(r.surfaces.reason)} | ${r.surfaces.status} |`,
    );
    lines.push(
      `| ${esc(r.screen)} | ${esc(r.theme)} | ${esc(r.fixture)} | horizontal overflow | ${r.overflow.scrollWidth} / ${r.overflow.clientWidth} | 0px | ${r.overflow.overflowPx}px | ${r.overflow.status} |`,
    );
    lines.push(
      `| ${esc(r.screen)} | ${esc(r.theme)} | ${esc(r.fixture)} | inner-box clipping | ${r.clipping.violations.length} clipped | 0 | - | ${r.clipping.status} |`,
    );
    lines.push(
      `| ${esc(r.screen)} | ${esc(r.theme)} | ${esc(r.fixture)} | fixed-position leaks | ${r.fixedLeaks.violations.length} leaks | 0 | - | ${r.fixedLeaks.status} |`,
    );
    lines.push(
      `| ${esc(r.screen)} | ${esc(r.theme)} | ${esc(r.fixture)} | hit targets | ${r.hitTargets.violations.length} undersized | >= ${r.hitTargets.minPx}px | - | ${r.hitTargets.status} |`,
    );
    const tol = safeNum(r.deltaTolerancePx ?? report?.deltaTolerancePx, DEFAULT_OPTIONS.deltaTolerancePx);
    for (const lm of r.landmarks || []) {
      const failing = (lm.deltas || []).filter((d) => d.status === 'FAIL');
      const summaryDelta = lm.missing
        ? 'missing landmark'
        : failing.length
          ? failing.map((d) => `${d.property} ${d.deltaPx > 0 ? '+' : ''}${d.deltaPx}px`).join(', ')
          : `within <= ${tol}px`;
      const measured = lm.missing ? 'missing' : (lm.deltas || []).length ? `${lm.deltas.length} props` : '-';
      lines.push(
        `| ${esc(r.screen)} | ${esc(r.theme)} | ${esc(r.fixture)} | ${esc(lm.name)} | ${measured} | +/-${tol}px | ${esc(summaryDelta)} | ${lm.status} |`,
      );
    }
  }

  return `${lines.join('\n')}\n`;
}

// ---------------------------------------------------------------------------
// Self-contained 3-panel HTML comparison board generator
// ---------------------------------------------------------------------------

function pillClass(status) {
  if (status === 'FAIL') return 'pill fail';
  if (status === 'WARN') return 'pill warn';
  return 'pill pass';
}

function renderSwatch(label, color, extra = '') {
  const safeColor = sanitizeCssColor(color);
  const shown = escapeHtml(color || 'unset');
  const note = extra ? ` <span class="muted">${escapeHtml(extra)}</span>` : '';
  return `<span class="swatch-chip"><span class="swatch-dot" style="background:${safeColor}"></span><span class="swatch-label">${escapeHtml(label)}</span><code>${shown}</code>${note}</span>`;
}

function renderPanelCard(title, badge, imgPath, altText) {
  const rel = sanitizeRelativeImagePath(imgPath);
  const body = rel
    ? `<img src="${escapeHtml(rel)}" alt="${escapeHtml(altText)}" loading="lazy" class="shot" />`
    : `<div class="shot-empty">No image captured</div>`;
  return `
      <figure class="panel-card">
        <figcaption class="panel-head">
          <span class="panel-title">${escapeHtml(title)}</span>
          <span class="panel-tag">${escapeHtml(badge)}</span>
        </figcaption>
        <div class="shot-wrap">${body}</div>
      </figure>`;
}

function renderDiffRows(diff) {
  if (!diff) return '';
  const rows = [];
  const fixtureLabel = escapeHtml(diff.fixture || 'live');

  rows.push(`<tr>
    <td>${fixtureLabel}</td>
    <td>3-tier surfaces</td>
    <td>${renderSwatch('page', diff.surfaces.page.color)} ${renderSwatch('panel', diff.surfaces.panel.color)} ${renderSwatch('raised', diff.surfaces.raised.color)}</td>
    <td>L(page) &lt; L(panel) &lt; L(raised)</td>
    <td>${escapeHtml(diff.surfaces.reason)}</td>
    <td><span class="${pillClass(diff.surfaces.status)}">${escapeHtml(diff.surfaces.status)}</span></td>
  </tr>`);

  rows.push(`<tr>
    <td>${fixtureLabel}</td>
    <td>Horizontal overflow</td>
    <td><code>${escapeHtml(`${safeNum(diff.overflow?.scrollWidth)} / ${safeNum(diff.overflow?.clientWidth)}`)}</code></td>
    <td><code>0px</code></td>
    <td><code>${escapeHtml(`${safeNum(diff.overflow?.overflowPx)}px`)}</code></td>
    <td><span class="${pillClass(diff.overflow?.status)}">${escapeHtml(diff.overflow?.status)}</span></td>
  </tr>`);

  const clipViolations = Array.isArray(diff.clipping?.violations) ? diff.clipping.violations : [];
  rows.push(`<tr>
    <td>${fixtureLabel}</td>
    <td>Inner-box clipping</td>
    <td><code>${escapeHtml(`${safeNum(clipViolations.length)} violation(s)`)}</code></td>
    <td><code>0</code></td>
    <td>${escapeHtml(clipViolations.map((v) => `${v.child} in ${v.ancestor}`).join('; ') || 'none')}</td>
    <td><span class="${pillClass(diff.clipping?.status)}">${escapeHtml(diff.clipping?.status)}</span></td>
  </tr>`);

  const leakViolations = Array.isArray(diff.fixedLeaks?.violations) ? diff.fixedLeaks.violations : [];
  rows.push(`<tr>
    <td>${fixtureLabel}</td>
    <td>Fixed-position leaks</td>
    <td><code>${escapeHtml(`${safeNum(leakViolations.length)} leak(s)`)}</code></td>
    <td><code>0</code></td>
    <td>${escapeHtml(leakViolations.map((v) => `${v.element} in ${v.container}`).join('; ') || 'none')}</td>
    <td><span class="${pillClass(diff.fixedLeaks?.status)}">${escapeHtml(diff.fixedLeaks?.status)}</span></td>
  </tr>`);

  const hitViolations = Array.isArray(diff.hitTargets?.violations) ? diff.hitTargets.violations : [];
  const hitChecked = safeNum(diff.hitTargets?.checked);
  const hitMinPx = safeNum(diff.hitTargets?.minPx, DEFAULT_OPTIONS.minHitTargetPx);
  rows.push(`<tr>
    <td>${fixtureLabel}</td>
    <td>Hit targets</td>
    <td><code>${escapeHtml(`${safeNum(hitViolations.length)} / ${hitChecked} undersized`)}</code></td>
    <td><code>&gt;= ${escapeHtml(`${hitMinPx}px`)}</code></td>
    <td>${escapeHtml(hitViolations.map((v) => `${v.selector} (${safeNum(v.width)}x${safeNum(v.height)})`).join('; ') || `all >= ${hitMinPx}px`)}</td>
    <td><span class="${pillClass(diff.hitTargets?.status)}">${escapeHtml(diff.hitTargets?.status)}</span></td>
  </tr>`);

  for (const lm of diff.landmarks || []) {
    const swatches = [
      lm.colors?.backgroundColor ? renderSwatch('bg', lm.colors.backgroundColor) : '',
      lm.colors?.color ? renderSwatch('fg', lm.colors.color) : '',
      lm.colors?.borderColor ? renderSwatch('bd', lm.colors.borderColor) : '',
    ]
      .filter(Boolean)
      .join(' ');
    for (const d of lm.deltas || []) {
      const baseText = d.baseline !== null ? `${d.baseline}px` : '—';
      const deltaText = d.deltaPx !== null ? `${d.deltaPx > 0 ? '+' : ''}${d.deltaPx}px` : '—';
      rows.push(`<tr>
        <td>${fixtureLabel}</td>
        <td><code>${escapeHtml(lm.name)}</code> · ${escapeHtml(d.property)}<div class="selector-sub">${escapeHtml(lm.selector)}</div></td>
        <td><code>${escapeHtml(`${d.actual}px`)}</code> ${swatches}</td>
        <td><code>${escapeHtml(baseText)}</code></td>
        <td><code>${escapeHtml(deltaText)}</code></td>
        <td><span class="${pillClass(d.status)}">${escapeHtml(d.status)}</span></td>
      </tr>`);
    }
  }

  return rows.join('\n');
}

/**
 * Generates a self-contained, zero-CDN, XSS-safe 3-panel HTML comparison board.
 */
export function generateBoard(report) {
  const wave = String(report?.wave || 'default');
  const panels = Array.isArray(report?.panels) ? report.panels : [];
  const allDiffs = panels.flatMap((p) => [p.clean, p.stress, p.baselineDiff].filter(Boolean));
  const totalFixNow = allDiffs.reduce((n, d) => n + safeNum(d.fixNowCount), 0);
  const totalWarn = allDiffs.reduce((n, d) => n + safeNum(d.warnCount), 0);
  const totalOverflowFails = safeNum(allDiffs.filter((d) => d.overflow?.status === 'FAIL').length);
  const totalTierFails = safeNum(allDiffs.filter((d) => d.surfaces?.status === 'FAIL').length);
  const overallStatus = totalFixNow > 0 ? 'FAIL' : totalWarn > 0 ? 'WARN' : 'PASS';
  const overallLabel = totalFixNow > 0 ? `FIX_NOW (${totalFixNow})` : totalWarn > 0 ? `WARN (${totalWarn})` : 'PASS';

  const sectionsHtml = panels
    .map((panel) => {
      const screen = String(panel.screen || 'main');
      const theme = String(panel.theme || 'warm-charcoal');
      const images = panel.images || {};
      const cleanDiff = panel.clean || null;
      const stressDiff = panel.stress || null;
      const baseDiff = panel.baselineDiff || null;
      const primaryDiff = cleanDiff || stressDiff || baseDiff;
      const sectionFixNow =
        safeNum(cleanDiff?.fixNowCount) + safeNum(stressDiff?.fixNowCount) + safeNum(baseDiff?.fixNowCount);
      const sectionWarn =
        safeNum(cleanDiff?.warnCount) + safeNum(stressDiff?.warnCount) + safeNum(baseDiff?.warnCount);
      const sectionStatus = sectionFixNow > 0 ? 'FAIL' : sectionWarn > 0 ? 'WARN' : 'PASS';

      const findings = [...(cleanDiff?.findings || []), ...(stressDiff?.findings || []), ...(baseDiff?.findings || [])];
      const findingsHtml = findings.length
        ? `<ul class="findings-list">${findings
            .map(
              (f) =>
                `<li><span class="${pillClass(f.severity)}">${escapeHtml(f.bucket || f.severity)}</span> <strong>${escapeHtml(f.category)}</strong> — ${escapeHtml(f.message)}</li>`,
            )
            .join('')}</ul>`
        : `<p class="clean-note">Zero mechanical findings for this screen and theme.</p>`;

      const tierBar = primaryDiff
        ? `<div class="tier-bar">
            ${renderSwatch('--page', primaryDiff.surfaces.page.color, primaryDiff.surfaces.page.luminance != null ? `L=${primaryDiff.surfaces.page.luminance}` : '')}
            ${renderSwatch('--panel', primaryDiff.surfaces.panel.color, primaryDiff.surfaces.panel.luminance != null ? `L=${primaryDiff.surfaces.panel.luminance}` : '')}
            ${renderSwatch('--raised', primaryDiff.surfaces.raised.color, primaryDiff.surfaces.raised.luminance != null ? `L=${primaryDiff.surfaces.raised.luminance}` : '')}
            <span class="${pillClass(primaryDiff.surfaces.status)}">Tiers: ${escapeHtml(primaryDiff.surfaces.status)}</span>
          </div>`
        : '';

      return `
  <section class="screen-block">
    <header class="screen-head">
      <div>
        <h2>${escapeHtml(screen)} <span class="theme-chip">${escapeHtml(theme)}</span></h2>
      </div>
      <span class="${pillClass(sectionStatus)}">${escapeHtml(sectionStatus)} · Fix now: ${escapeHtml(sectionFixNow)}</span>
    </header>
    ${tierBar}
    <div class="panel-grid">
      ${renderPanelCard('Locked Mockup', 'Reference 1440×900 @2x', images.mockup, `${screen} ${theme} locked mockup`)}
      ${renderPanelCard('Fixture A (Clean Mirror)', '1:1 Fidelity Floor', images.clean, `${screen} ${theme} Fixture A clean mirror`)}
      ${renderPanelCard('Fixture B (Korean 54-Session Stress)', 'Real-World Density', images.stress, `${screen} ${theme} Fixture B stress`)}
    </div>
    <div class="findings-box">
      <h3>Mechanical Findings</h3>
      ${findingsHtml}
    </div>
    <details class="metrics-details" open>
      <summary>Computed-Style Numeric Diff (getComputedStyle)</summary>
      <div class="table-scroll">
        <table class="diff-table">
          <thead>
            <tr>
              <th>Fixture</th>
              <th>Landmark / Check</th>
              <th>Measured</th>
              <th>Baseline / Limit</th>
              <th>Delta / Notes</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            ${renderDiffRows(cleanDiff)}
            ${renderDiffRows(stressDiff)}
            ${renderDiffRows(baseDiff)}
          </tbody>
        </table>
      </div>
    </details>
  </section>`;
    })
    .join('\n');

  return `<!DOCTYPE html>
<html lang="en" data-viewer-theme="dark">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>Visual Craft Gate — ${escapeHtml(wave)}</title>
  <style>
    :root {
      --v-page: #141413;
      --v-panel: #1d1c1a;
      --v-raised: #272523;
      --v-text: #ece9e3;
      --v-muted: #a6a199;
      --v-line: #33302d;
      --v-pass-bg: #1c3123;
      --v-pass-fg: #8cd19e;
      --v-warn-bg: #362a16;
      --v-warn-fg: #e6b864;
      --v-fail-bg: #3a1d1c;
      --v-fail-fg: #f18d84;
      --v-accent: #d97757;
    }
    :root[data-viewer-theme="light"] {
      --v-page: #f1f2f0;
      --v-panel: #fafbf9;
      --v-raised: #ffffff;
      --v-text: #23272b;
      --v-muted: #51585d;
      --v-line: #e2e4e1;
      --v-pass-bg: #e7f4eb;
      --v-pass-fg: #2b643b;
      --v-warn-bg: #fbf2df;
      --v-warn-fg: #82570c;
      --v-fail-bg: #fae9e7;
      --v-fail-fg: #9c332b;
      --v-accent: #9f500f;
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      padding: 24px;
      background: var(--v-page);
      color: var(--v-text);
      font: 13px/1.5 -apple-system, BlinkMacSystemFont, "SF Pro Text", "Apple SD Gothic Neo", sans-serif;
    }
    .topbar {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 16px;
      padding: 16px 20px;
      background: var(--v-panel);
      border: 1px solid var(--v-line);
      border-radius: 12px;
      margin-bottom: 20px;
    }
    .topbar h1 { margin: 0 0 4px; font-size: 18px; font-weight: 600; }
    .topbar p { margin: 0; color: var(--v-muted); font-size: 12px; }
    .verdict-row { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
    .toggle-btn {
      appearance: none;
      border: 1px solid var(--v-line);
      background: var(--v-raised);
      color: var(--v-text);
      border-radius: 8px;
      padding: 6px 12px;
      min-height: 30px;
      font: inherit;
      cursor: pointer;
    }
    .pill {
      display: inline-flex;
      align-items: center;
      padding: 2px 8px;
      border-radius: 999px;
      font-size: 11px;
      font-weight: 600;
      letter-spacing: 0.02em;
    }
    .pill.pass { background: var(--v-pass-bg); color: var(--v-pass-fg); }
    .pill.warn { background: var(--v-warn-bg); color: var(--v-warn-fg); }
    .pill.fail { background: var(--v-fail-bg); color: var(--v-fail-fg); }
    .screen-block {
      background: var(--v-panel);
      border: 1px solid var(--v-line);
      border-radius: 12px;
      padding: 18px;
      margin-bottom: 20px;
    }
    .screen-head {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      margin-bottom: 12px;
    }
    .screen-head h2 { margin: 0; font-size: 15px; display: flex; align-items: center; gap: 8px; }
    .theme-chip {
      font-size: 11px;
      font-weight: 500;
      color: var(--v-muted);
      background: var(--v-raised);
      border: 1px solid var(--v-line);
      padding: 2px 8px;
      border-radius: 6px;
    }
    .tier-bar {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: 8px;
      margin-bottom: 14px;
    }
    .swatch-chip {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      background: var(--v-raised);
      border: 1px solid var(--v-line);
      border-radius: 6px;
      padding: 2px 7px;
      font-size: 11px;
    }
    .swatch-dot {
      width: 11px;
      height: 11px;
      border-radius: 3px;
      border: 1px solid var(--v-line);
      display: inline-block;
    }
    .swatch-label { color: var(--v-muted); }
    .panel-grid {
      display: grid;
      grid-template-columns: repeat(3, minmax(0, 1fr));
      gap: 12px;
      margin-bottom: 14px;
    }
    @media (max-width: 1100px) {
      .panel-grid { grid-template-columns: 1fr; }
    }
    .panel-card {
      margin: 0;
      background: var(--v-raised);
      border: 1px solid var(--v-line);
      border-radius: 10px;
      overflow: hidden;
    }
    .panel-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      padding: 8px 12px;
      border-bottom: 1px solid var(--v-line);
      font-size: 12px;
    }
    .panel-title { font-weight: 600; }
    .panel-tag { color: var(--v-muted); font-size: 11px; }
    .shot-wrap { background: var(--v-page); min-height: 180px; display: flex; align-items: center; justify-content: center; }
    .shot { width: 100%; height: auto; display: block; cursor: zoom-in; }
    .shot-empty { color: var(--v-muted); padding: 32px 12px; font-size: 12px; }
    .findings-box { margin-bottom: 12px; }
    .findings-box h3 { margin: 0 0 6px; font-size: 12px; color: var(--v-muted); text-transform: uppercase; letter-spacing: 0.05em; }
    .findings-list { margin: 0; padding-left: 18px; }
    .findings-list li { margin: 4px 0; }
    .clean-note { margin: 0; color: var(--v-muted); font-size: 12px; }
    .metrics-details summary { cursor: pointer; font-weight: 600; margin-bottom: 8px; }
    .table-scroll { overflow-x: auto; }
    .diff-table { width: 100%; border-collapse: collapse; font-size: 12px; }
    .diff-table th, .diff-table td {
      text-align: left;
      padding: 7px 10px;
      border-bottom: 1px solid var(--v-line);
      vertical-align: top;
    }
    .diff-table th { color: var(--v-muted); font-weight: 600; }
    .selector-sub { color: var(--v-muted); font-size: 11px; }
    .muted { color: var(--v-muted); }
    code { font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 11px; }
    .lightbox {
      position: fixed;
      inset: 0;
      background: rgba(0, 0, 0, 0.82);
      display: none;
      align-items: center;
      justify-content: center;
      padding: 24px;
      z-index: 999;
    }
    .lightbox.open { display: flex; }
    .lightbox img { max-width: 96vw; max-height: 92vh; border-radius: 8px; }
  </style>
</head>
<body>
  <header class="topbar">
    <div>
      <h1>Visual Craft Gate — ${escapeHtml(wave)}</h1>
      <p>3-Panel Comparison Board · Locked Mockup | Fixture A (Clean Mirror) | Fixture B (Korean 54-Session Stress)</p>
    </div>
    <div class="verdict-row">
      <span class="${pillClass(overallStatus)}">Verdict: ${escapeHtml(overallLabel)}</span>
      <span class="${pillClass(totalFixNow > 0 ? 'FAIL' : 'PASS')}">Fix now: ${escapeHtml(totalFixNow)}</span>
      <span class="${pillClass(totalTierFails > 0 ? 'FAIL' : 'PASS')}">Contrast tiers: ${totalTierFails > 0 ? `${escapeHtml(totalTierFails)} fail` : 'OK'}</span>
      <span class="${pillClass(totalOverflowFails > 0 ? 'FAIL' : 'PASS')}">Overflow: ${totalOverflowFails > 0 ? `${escapeHtml(totalOverflowFails)} fail` : '0px'}</span>
      <button type="button" class="toggle-btn" id="viewer-toggle">Toggle Light / Dark</button>
    </div>
  </header>

  ${sectionsHtml || '<section class="screen-block"><p class="clean-note">No panels recorded.</p></section>'}

  <div class="lightbox" id="lightbox" role="dialog" aria-label="Image zoom">
    <img id="lightbox-img" alt="" />
  </div>
  <script>
    (function () {
      var root = document.documentElement;
      var btn = document.getElementById('viewer-toggle');
      if (btn) {
        btn.addEventListener('click', function () {
          root.dataset.viewerTheme = root.dataset.viewerTheme === 'light' ? 'dark' : 'light';
        });
      }
      var box = document.getElementById('lightbox');
      var img = document.getElementById('lightbox-img');
      document.addEventListener('click', function (ev) {
        var t = ev.target;
        if (t && t.classList && t.classList.contains('shot')) {
          img.src = t.getAttribute('src') || '';
          img.alt = t.getAttribute('alt') || '';
          box.classList.add('open');
        } else if (t === box) {
          box.classList.remove('open');
        }
      });
      document.addEventListener('keydown', function (ev) {
        if (ev.key === 'Escape' && box) box.classList.remove('open');
      });
    })();
  </script>
</body>
</html>
`;
}

// ---------------------------------------------------------------------------
// CLI argument parsing & execution modes
// ---------------------------------------------------------------------------

export function parseArgs(argv) {
  const opts = {
    wave: 'default',
    out: null,
    mockup: null,
    liveUrl: null,
    boardOnly: false,
    metricsPath: null,
    themes: [...DEFAULT_THEMES],
    fixtures: [...DEFAULT_FIXTURES],
    screens: ['main'],
    viewport: { ...DEFAULT_VIEWPORT },
    strict: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`Missing value for ${arg}`);
      return argv[++i];
    };
    if (arg === '-h' || arg === '--help') {
      opts.help = true;
    } else if (arg === '--board-only') {
      opts.boardOnly = true;
    } else if (arg === '--strict') {
      opts.strict = true;
    } else if (arg === '--out') {
      opts.out = next();
    } else if (arg === '--wave') {
      opts.wave = safeFileStem(next());
    } else if (arg === '--mockup') {
      opts.mockup = next();
    } else if (arg === '--live-url') {
      opts.liveUrl = next();
    } else if (arg === '--metrics') {
      opts.metricsPath = next();
    } else if (arg === '--themes') {
      opts.themes = next()
        .split(',')
        .map((s) => safeFileStem(s.trim()))
        .filter(Boolean);
    } else if (arg === '--fixtures') {
      opts.fixtures = next()
        .split(',')
        .map((s) => safeFileStem(s.trim()))
        .filter(Boolean);
    } else if (arg === '--screens') {
      opts.screens = next()
        .split(',')
        .map((s) => safeFileStem(s.trim()))
        .filter(Boolean);
    } else if (arg === '--viewport') {
      const val = next();
      const m = val.match(/^(\d+)x(\d+)$/i);
      if (!m) throw new Error(`Invalid --viewport "${val}" (expected WxH, e.g. 1440x900)`);
      opts.viewport = { width: Number(m[1]), height: Number(m[2]), deviceScaleFactor: 2 };
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }

  if (!opts.out) {
    opts.out = path.join('.scratch', 'visual-gates', safeFileStem(opts.wave));
  }
  return opts;
}

function colorSchemeForTheme(theme) {
  return DARK_THEME_NAMES.has(String(theme || '').toLowerCase()) ? 'dark' : 'light';
}

async function loadPlaywright() {
  const scriptDir = path.dirname(fileURLToPath(import.meta.url));
  const webPkg = path.resolve(scriptDir, '../web/package.json');
  if (fs.existsSync(webPkg)) {
    const req = createRequire(webPkg);
    for (const pkgName of ['@playwright/test', 'playwright']) {
      try {
        const loaded = req(pkgName);
        if (loaded?.chromium) return loaded;
      } catch {
        // try next package
      }
    }
  }
  for (const mod of ['@playwright/test', 'playwright']) {
    try {
      const loaded = await import(mod);
      if (loaded?.chromium) return loaded;
    } catch {
      // try next candidate
    }
  }
  throw new Error(
    'Playwright is required for live/mockup capture. Install web dependencies or pass --board-only for offline board generation.',
  );
}

async function captureWithPlaywright(opts) {
  const pw = await loadPlaywright();
  fs.mkdirSync(opts.out, { recursive: true });
  const browser = await pw.chromium.launch();
  const entries = [];

  try {
    for (const screen of opts.screens) {
      for (const theme of opts.themes) {
        const colorScheme = colorSchemeForTheme(theme);
        const context = await browser.newContext({
          viewport: { width: opts.viewport.width, height: opts.viewport.height },
          deviceScaleFactor: opts.viewport.deviceScaleFactor,
          colorScheme,
          reducedMotion: 'reduce',
        });
        const images = {};
        let baseline = null;
        const fixtureSnapshots = {};

        try {
          if (opts.mockup) {
            const mockupAbs = path.resolve(opts.mockup);
            const page = await context.newPage();
            await page.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
            await page.goto(pathToFileURL(mockupAbs).href, { waitUntil: 'networkidle' });
            const fileName = `${safeFileStem(screen)}-${safeFileStem(theme)}-mockup.png`;
            await page.screenshot({ path: path.join(opts.out, fileName), animations: 'disabled' });
            baseline = await extractMetrics(page, { screen, theme, fixture: 'mockup' });
            images.mockup = fileName;
            await page.close();
          }

          if (opts.liveUrl) {
            // Live Nunchiro theme switching:
            // 1. Seed localStorage['nunchiro.settings.v1'] with themeMode='system' (default picks are
            //    Warm Charcoal for dark and Stone Light for light) before page scripts run.
            // 2. Call page.emulateMedia({ colorScheme }) so prefers-color-scheme selects Warm Charcoal / Stone Light.
            // 3. Also pass ?theme=&fixture=(&screen=) query params for standalone preview harnesses.
            for (const fixture of opts.fixtures) {
              const page = await context.newPage();
              await page.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
              await page.addInitScript(() => {
                try {
                  const key = 'nunchiro.settings.v1';
                  const existing = JSON.parse(window.localStorage.getItem(key) || '{}');
                  const merged = existing && typeof existing === 'object' ? { ...existing, themeMode: 'system' } : { themeMode: 'system' };
                  window.localStorage.setItem(key, JSON.stringify(merged));
                } catch {
                  // ignore storage errors on opaque origins
                }
              });
              const url = new URL(opts.liveUrl);
              url.searchParams.set('theme', theme);
              url.searchParams.set('fixture', fixture);
              if (screen !== 'main') url.searchParams.set('screen', screen);
              await page.goto(url.toString(), { waitUntil: 'networkidle' });
              const fileName = `${safeFileStem(screen)}-${safeFileStem(theme)}-${safeFileStem(fixture)}.png`;
              await page.screenshot({ path: path.join(opts.out, fileName), animations: 'disabled' });
              fixtureSnapshots[fixture] = await extractMetrics(page, { screen, theme, fixture });
              images[fixture] = fileName;
              await page.close();
            }
          }
        } finally {
          await context.close();
        }

        entries.push({
          screen,
          theme,
          images,
          baseline,
          clean: fixtureSnapshots.clean || null,
          stress: fixtureSnapshots.stress || null,
        });
      }
    }
  } finally {
    await browser.close();
  }

  return entries;
}

function loadBoardOnlyEntries(opts) {
  const inputPath = opts.metricsPath || path.join(opts.out, 'metrics.json');
  if (fs.existsSync(inputPath)) {
    const parsed = JSON.parse(fs.readFileSync(inputPath, 'utf8'));
    if (Array.isArray(parsed.entries)) return parsed.entries;
    if (Array.isArray(parsed.panels)) {
      return parsed.panels.map((p) => ({
        screen: p.screen,
        theme: p.theme,
        images: p.images || {},
        baseline: p.baseline || null,
        baselineDiff: p.baselineDiff || null,
        cleanDiff: p.clean || null,
        stressDiff: p.stress || null,
      }));
    }
  }

  const entries = [];
  for (const screen of opts.screens) {
    for (const theme of opts.themes) {
      const images = {};
      for (const kind of ['mockup', ...opts.fixtures]) {
        const candidate = `${safeFileStem(screen)}-${safeFileStem(theme)}-${safeFileStem(kind)}.png`;
        if (fs.existsSync(path.join(opts.out, candidate))) {
          images[kind] = candidate;
        }
      }
      entries.push({ screen, theme, images, baseline: null, clean: null, stress: null });
    }
  }
  return entries;
}

function buildReport(wave, entries) {
  const panels = entries.map((entry) => {
    const baseline = entry.baseline ? extractMetrics(entry.baseline) : null;
    const clean = entry.cleanDiff
      ? entry.cleanDiff
      : entry.clean
        ? diffMetrics(extractMetrics(entry.clean), baseline)
        : null;
    const stress = entry.stressDiff
      ? entry.stressDiff
      : entry.stress
        ? diffMetrics(extractMetrics(entry.stress), baseline)
        : null;
    const baselineDiff = entry.baselineDiff
      ? entry.baselineDiff
      : !clean && !stress && baseline
        ? diffMetrics(baseline, null)
        : null;
    return {
      screen: entry.screen || 'main',
      theme: entry.theme || 'warm-charcoal',
      images: entry.images || {},
      baseline,
      clean,
      stress,
      ...(baselineDiff ? { baselineDiff } : {}),
    };
  });

  const allDiffs = panels.flatMap((p) => [p.clean, p.stress, p.baselineDiff].filter(Boolean));
  const fixNowCount = allDiffs.reduce((n, d) => n + safeNum(d.fixNowCount), 0);
  const warnCount = allDiffs.reduce((n, d) => n + safeNum(d.warnCount), 0);
  const verdict = fixNowCount > 0 ? 'FAIL' : warnCount > 0 ? 'WARN' : 'PASS';

  return {
    wave,
    generatedAt: new Date().toISOString(),
    verdict,
    evaluatedCount: allDiffs.length,
    fixNowCount,
    warnCount,
    panels,
  };
}

export async function runCli(argv = process.argv.slice(2), env = process.env) {
  let opts;
  try {
    opts = parseArgs(argv);
  } catch (err) {
    console.error(`visual-gate: ${err.message}`);
    console.error('Run with --help for usage.');
    return 2;
  }

  if (opts.help) {
    process.stdout.write(USAGE);
    return 0;
  }

  try {
    assertSafeNunchiroHome(env);
  } catch (err) {
    console.error(err.message);
    return 2;
  }

  if (!opts.boardOnly && !opts.mockup && !opts.liveUrl) {
    console.error('visual-gate: pass --board-only, or provide --mockup and/or --live-url.');
    return 2;
  }

  let report;
  let boardOut;
  try {
    const entries = opts.boardOnly ? loadBoardOnlyEntries(opts) : await captureWithPlaywright(opts);
    report = buildReport(opts.wave, entries);

    fs.mkdirSync(opts.out, { recursive: true });
    const stem = safeFileStem(opts.wave);
    const metricsOut = path.join(opts.out, 'metrics.json');
    boardOut = path.join(opts.out, `${stem}.html`);
    const summaryOut = path.join(opts.out, `${stem}-summary.md`);

    fs.writeFileSync(metricsOut, `${JSON.stringify(report, null, 2)}\n`, 'utf8');
    fs.writeFileSync(boardOut, generateBoard(report), 'utf8');
    fs.writeFileSync(summaryOut, formatMarkdownSummary(report), 'utf8');
  } catch (err) {
    console.error(`visual-gate: ${err?.message || err}`);
    return 2;
  }

  process.stdout.write(
    `visual-gate: ${report.verdict} (fixNow=${report.fixNowCount}, warn=${report.warnCount}, evaluated=${report.evaluatedCount}) -> ${boardOut}\n`,
  );

  if (opts.strict && (report.fixNowCount > 0 || report.evaluatedCount === 0)) {
    if (report.evaluatedCount === 0) {
      console.error('visual-gate: --strict failed because zero diffs/panels were evaluated.');
    }
    return 1;
  }
  return 0;
}

const isDirectEntry =
  process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isDirectEntry) {
  runCli().then(
    (code) => {
      process.exitCode = code;
    },
    (err) => {
      console.error(`visual-gate: ${err?.message || err}`);
      process.exitCode = 2;
    },
  );
}
