/** Color math, WCAG 2.1 contrast and number rounding for scripts/visual-gate.mjs. */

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

export function round2(n) {
  return Math.round(n * 100) / 100;
}

export function round4(n) {
  return Math.round(n * 10000) / 10000;
}

export function parsePx(value) {
  if (typeof value === 'number' && Number.isFinite(value)) return round2(value);
  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (!trimmed || trimmed === 'normal' || trimmed === 'none' || trimmed === 'auto') return null;
    const n = parseFloat(trimmed);
    return Number.isFinite(n) ? round2(n) : null;
  }
  return null;
}
