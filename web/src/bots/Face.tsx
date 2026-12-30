// A bot's face: built-in 36 geometric faces, or an optional sidecar portrait (`team/<id>/face.{png,json}`).
// Portraits load over the authenticated WebSocket as `data:image/png;base64,...` (working in both the Mac
// Tauri window and paired browsers under `img-src 'self' data:`), are framed in `face.tile` tokens, and
// preserve the orange `data-you` waiting ring + 10px status pip even at <20px. Drawn extras come exclusively
// from the closed word allowlist — never raw SVG strings.
import { useState, type CSSProperties } from 'react';
import type { T } from '../i18n';
import { faceLink, type Fleet } from '../machines/fleet';
import { sessionName } from '../sessionNames';
import { shownStatus, type Session } from '../types';
import { FACE_ACCENTS, LEAD_FACE, type BotFace, type Eyes, type FaceSidecar } from './bots';
import { useFaceDataUrl, type Linked } from './faceRpc';
import './bots.css';

// No colour is written here: each part has a class, and bots.css gives it a --face-* token (tokens.css) by the tile.
function Head({ shape }: { shape: string }) {
  if (shape === 'bot')
    return (
      <>
        <path className="f-inks" d="M32 20V10" strokeWidth="3.5" strokeLinecap="round" />
        <circle className="f-ink" cx="32" cy="9" r="4" />
        <rect className="f-ink" x="9" y="19" width="46" height="52" rx="17" />
      </>
    );
  return (
    <>
      {shape === 'cat' && <path className="f-ink f-inks" d="M12 31 15 10 30 21ZM52 31 49 10 34 21Z" strokeWidth="4" strokeLinejoin="round" />}
      {shape === 'bear' && (
        <>
          <circle className="f-ink" cx="14" cy="23" r="8" />
          <circle className="f-ink" cx="50" cy="23" r="8" />
        </>
      )}
      {shape === 'bun' && (
        <>
          <ellipse className="f-ink" cx="21" cy="16" rx="6" ry="13" />
          <ellipse className="f-ink" cx="43" cy="16" rx="6" ry="13" />
        </>
      )}
      {shape === 'drop' && <path className="f-ink" d="M32 6c8 6 8 13 0 17-8-4-8-11 0-17Z" />}
      <circle className="f-ink" cx="32" cy="42" r="23" />
    </>
  );
}
const Eye = ({ x, y, ry, shine }: { x: number; y: number; ry: number; shine: number }) => (
  <>
    <ellipse className="f-eye" cx={x} cy={y} rx="3.3" ry={ry} />
    <circle className="f-shine" cx={x - 1} cy={y + shine} r="1.2" />
  </>
);
function EyesOf({ eyes }: { eyes: Eyes }) {
  if (eyes === 'look')
    return (
      <>
        <Eye x={25.5} y={44} ry={4.6} shine={-1.8} />
        <Eye x={38.5} y={44} ry={4.6} shine={-1.8} />
        <ellipse className="f-eye" cx="32" cy="52.5" rx="1.9" ry="2.2" />
      </>
    );
  if (eyes === 'work')
    return (
      <>
        <path className="f-line" d="M21.5 41h8M34.5 41h8" />
        <g className="scan">
          <Eye x={25.5} y={46} ry={3.1} shine={0.6} />
          <Eye x={38.5} y={46} ry={3.1} shine={0.6} />
        </g>
        <path className="f-line" d="M29.8 52.4h4.4" />
      </>
    );
  return (
    <>
      <path className="f-line" d="M22 44q3.5 3.2 7 0M35 44q3.5 3.2 7 0" />
      <path className="f-line" d="M29.8 51q2.2 1.8 4.4 0" />
    </>
  );
}

/** Closed allowlist of drawn extras rendered as static trusted JSX shapes. */
function DrawnExtra({ kind }: { kind: string }) {
  switch (kind) {
    case 'glasses':
      return (
        <g className="f-extra" aria-hidden="true">
          <circle className="f-extra-s" cx="25" cy="44" r="6" />
          <circle className="f-extra-s" cx="39" cy="44" r="6" />
          <path className="f-extra-s" d="M31 44h2" />
        </g>
      );
    case 'hat':
      return (
        <g className="f-extra" aria-hidden="true">
          <rect className="f-extra-f" x="15" y="13" width="34" height="6" rx="3" />
          <rect className="f-extra-f" x="21" y="5" width="22" height="10" rx="3" />
        </g>
      );
    case 'badge':
      return (
        <g className="f-extra" aria-hidden="true">
          <circle className="f-extra-f" cx="51" cy="51" r="6.5" />
          <circle className="f-shine" cx="51" cy="51" r="2.2" />
        </g>
      );
    case 'headphones':
      return (
        <g className="f-extra" aria-hidden="true">
          <path className="f-extra-s" d="M12 39a20 20 0 0 1 40 0" />
          <rect className="f-extra-f" x="7" y="34" width="6" height="13" rx="3" />
          <rect className="f-extra-f" x="51" y="34" width="6" height="13" rx="3" />
        </g>
      );
    case 'visor':
      return (
        <g className="f-extra" aria-hidden="true">
          <rect className="f-extra-f f-visor" x="17" y="39" width="30" height="9" rx="4.5" />
        </g>
      );
    case 'spark':
      return (
        <g className="f-extra" aria-hidden="true">
          <path className="f-extra-f" d="M52 8l1.6 4.4L58 14l-4.4 1.6L52 20l-1.6-4.4L46 14l4.4-1.6Z" />
        </g>
      );
    default:
      return null;
  }
}

/** One face. `size` in px; its label is "<name>, resting | working | needs you". */
export function Face({
  t,
  face: frame,
  name,
  eyes,
  size = 40,
  botId,
  sidecar: here,
  previewSrc,
  offerStage,
  offerSha256,
  linked,
}: {
  t: T;
  face: BotFace;
  name: string;
  eyes: Eyes;
  size?: number;
  botId?: string;
  sidecar?: FaceSidecar | null;
  previewSrc?: string;
  offerStage?: string;
  offerSha256?: string;
  /** The bot of another Mac, with the hash of its portrait; an older Mac names none. */
  linked?: Linked & { sha256?: string };
}) {
  // Nothing of the bot here with that id: neither its picture nor the frame of its drawing.
  const [face, sidecar] = linked ? [LEAD_FACE, undefined] : [frame, here];
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const label = t('bots.face', { name, state: t(`bots.state.${eyes}`) });
  const portrait = linked ? linked.sha256 : sidecar?.kind === 'image' ? sidecar.sha256 : undefined;
  const rpcKind = !previewSrc ? (offerStage && offerSha256 ? 'offer' : portrait && botId ? 'bot' : null) : null;
  const rpcId = rpcKind === 'offer' ? offerStage : rpcKind === 'bot' ? botId : undefined;
  const rpcSha = rpcKind === 'offer' ? offerSha256 : rpcKind === 'bot' ? portrait : undefined;
  const rpcSrc = useFaceDataUrl(rpcKind, rpcId, rpcSha, linked);
  const imgSrc = previewSrc ?? rpcSrc;
  const showImg = Boolean(imgSrc && failedSrc !== imgSrc);
  const drawnAccent = sidecar?.kind === 'drawn' && (FACE_ACCENTS as readonly string[]).includes(sidecar.accent) ? sidecar.accent : undefined;
  const drawnExtra = sidecar?.kind === 'drawn' ? sidecar.extra : 'none';
  // A bot with a portrait never shows a drawing in its place: while it loads, or when it fails, the first letter stands.
  const letter = !showImg && (!!linked || !!portrait || !!offerSha256);
  const showPip = eyes === 'look' || ((showImg || letter) && eyes === 'work');
  return (
    <span
      className="face"
      data-shape={face.shape}
      data-tile={face.tile}
      data-accent={drawnAccent}
      data-portrait={showImg ? 'image' : sidecar?.kind === 'drawn' ? 'drawn' : undefined}
      data-eyes={eyes}
      data-you={eyes === 'look' || undefined}
      style={{ '--s': `${size}px` } as CSSProperties}
    >
      {showImg ? (
        <img className="f-img" src={imgSrc!} alt={label} onError={() => setFailedSrc(imgSrc)} />
      ) : letter ? (
        <span className="f-letter" role="img" aria-label={label} style={{ fontSize: Math.round(size * 0.55) }}>
          {[...name.trim()][0]?.toUpperCase()}
        </span>
      ) : (
        <svg viewBox="0 0 64 64" role="img" aria-label={label}>
          <rect className="f-tile" width="64" height="64" />
          <Head shape={face.shape} />
          {face.shape === 'bot' ? <rect className="f-skin" x="15" y="31" width="34" height="28" rx="12" /> : <ellipse className="f-skin" cx="32" cy="47" rx="16.5" ry="14" />}
          <ellipse className="f-blush" cx="20" cy="50.5" rx="2.6" ry="1.6" />
          <ellipse className="f-blush" cx="44" cy="50.5" rx="2.6" ry="1.6" />
          <EyesOf eyes={eyes} />
          <DrawnExtra kind={drawnExtra} />
        </svg>
      )}
      {showPip && <span className="f-pip" data-eyes={eyes} aria-hidden="true" />}
    </span>
  );
}

/** The face of a session that is the seat of a bot of another Mac: its picture, name and state come from its own row, never
 *  from the bot here with that id. Undefined for any other session. */
export function farFace(t: T, fleet: Fleet, s: Session, size: number, eyes: Eyes = shownStatus(s) === 'working' ? 'work' : 'rest') {
  const linked = faceLink(fleet, s);
  return linked && <Face t={t} face={LEAD_FACE} name={sessionName(s)} eyes={eyes} size={size} botId={s.teammate} linked={linked} />;
}
