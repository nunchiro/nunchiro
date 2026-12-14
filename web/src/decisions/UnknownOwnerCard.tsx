// Forward-compatible fail-closed read-only card for an unrecognized future `OwnerAsk` variant (ADR 0004):
// preserves identity and sanitized text, states the window/core version mismatch, and offers zero mutating actions.
import { plain } from '../chat/pending';
import type { T } from '../tree/DecisionLine';
import type { Decision } from '../types';

export function UnknownOwnerCard({ d, t }: { d: Decision; t: T }) {
  const kind = d.owner?.type ?? 'unknown';
  const label = plain(d.text);
  return (
    <div className="deccard hosted" role="group" aria-label={label} data-unknown-owner-kind={kind}>
      <div className="dc-item" data-item={d.id}>
        <p className="dc-what">{label}</p>
        <p className="dc-why">{t('settings.err.version')}</p>
      </div>
    </div>
  );
}
