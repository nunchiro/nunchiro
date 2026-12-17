// Where the owner is about to type: the app as macOS verified it and the address Nunchiro read from the live page
// (crates/nunchiro-vocab/src/place.rs). Nothing an agent wrote may be shown in here.
import { plain } from '../chat/pending';
import { Icon } from '../icons/Icon';
import type { T } from '../i18n';
import type { SitePlace, VerifiedPlace } from '../wire/hands.gen';
import './verified-place.css';

export type WebPlace = NonNullable<VerifiedPlace['web']>;

/** The whole address with the part that somebody had to register in bold. A host is ASCII here, so nothing can hide in it. */
function Address({ site }: { site: SitePlace }) {
  return (
    <bdi className="vp-site" dir="ltr">
      {site.origin.slice(0, site.origin.indexOf('://') + 3)}
      {site.before}
      <b>{site.domain}</b>
      {site.after}
    </bdi>
  );
}

/** Whether a saved login could be filled here (`VerifiedPlace::may_fill`), and never after the address changed. */
export const mayFill = (web: WebPlace | undefined, moved: boolean) => !moved && (!web || web.state === 'ok');

/** `place`: a Mac app; `web` alone: the in-app browser, which is Nunchiro itself. */
export function VerifiedPlaceBanner({ place, web = place?.web, moved = false, t }: { place?: VerifiedPlace; web?: WebPlace; moved?: boolean; t: T }) {
  const site = web?.state === 'unread' ? undefined : web?.site;
  const idn = !!site?.idn || !!web?.outer?.idn;
  const warn =
    web?.state === 'http' ? t('hands.place.http')
    : web?.state === 'frame_origin_mismatch' ? t('hands.place.frame', { outer: web.outer?.origin ?? '' })
    : web && !site ? t('hands.place.unread')
    : '';
  return (
    <div className="vp" role="group" aria-label={t('hands.place.name')} data-verified-place={web ? (site ? web.state : 'unread') : 'app'} data-fill={mayFill(web, moved) ? 'ready' : 'off'}>
      {place && (
        <p className="vp-app">
          <b>{plain(place.app_name || place.bundle_id)}</b>
          <span className="vp-ok">
            <Icon name="check" size={12} />
            {t('hands.place.verified')}
          </span>
          {place.signer && <span>{plain(place.signer)}</span>}
          <span className="mono">{plain(place.bundle_id)}</span>
          <span>{place.team_id === 'APPLE' ? t('hands.ask.system') : t('hands.ask.team', { id: plain(place.team_id) })}</span>
        </p>
      )}
      {site ? (
        <p className="vp-line">
          <Address site={site} />
          {idn && <span className="vp-badge">{t('hands.place.idn')}</span>}
        </p>
      ) : (
        !web && <p className="vp-line">{t('hands.place.noSite')}</p>
      )}
      {/* Always in the page: a live region inserted already holding its text is often not announced. */}
      <div role="status">
        {moved && <p className="vp-moved">{t('hands.place.moved')}</p>}
        {warn && <p className="vp-warn">{warn}</p>}
        {idn && <p className="vp-warn">{t('hands.place.idnWhy')}</p>}
      </div>
    </div>
  );
}
