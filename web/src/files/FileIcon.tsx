// Reusable theme-CSS-variable file/folder SVG icon (shared by Files Explorer, Diff panel, and future @ Files).
import { useEffect } from 'react';
import { ensureSprite, iconFor, iconTone, type FolderTier } from './icons';
import { baseName } from './open';

export function FileIcon({
  name,
  kind = 'file',
  open = false,
  tier,
  className = 'fi',
}: {
  name: string;
  kind?: string;
  open?: boolean;
  tier?: FolderTier;
  className?: string;
}) {
  useEffect(ensureSprite, []);
  const sym = iconFor(baseName(name), kind, open);
  const tone = iconTone(sym, tier);
  return (
    <svg className={className} data-tone={tone} aria-hidden="true" focusable="false">
      <use href={`#fi-${sym}`} />
    </svg>
  );
}
