// Settings > Keyboard > Hints: the prefix and the hint chords with a live preview, the kind keys, and the keyboard drawing
// with the hint alphabet. Blue is a hint letter and orange is a kind key, in the preview, the legend and the drawing.
import { PLAIN } from '../../plainText';
import { useEffect, useState } from 'react';
import { DEFAULT_HINT_KEYS, DRAWN, effectiveAlphabet, KINDS, letterOf, REGIONS, resetHintBindings, ROWS, typedKey, type Kind, type Region } from '../../hintLabels';
import type { Settings } from '../../settings';
import type { Key } from '../../i18n';
import { composing, conflicts, captureKeys, imeKey, isModifier, label, merge, type Bindings } from '../../keys';
import { useHintAlphabet } from './HintAlphabet';
import { HintLegend, HintPreview, IDLE, type PreviewView } from './HintPreview';
import { Reset, Row, Sec, Seg } from '../shell/Row';
import './hints.css';

type T = (key: Key, args?: Record<string, string | number>) => string;
/** The Keyboard page listens: Change on the prefix row below starts the recorder of the prefix card above. */
export const PREFIX_EVENT = 'nunchiro:keys.prefix';
const PREFIX_CHOICES = { dot: ['Control+Period'], space: ['Control+Space'], both: ['Control+Period', 'Control+Space'] } as const;
const AREAS = Object.keys(REGIONS) as Region[];
// The two default prefix chords as the mockup and the docs write them; any other chord reads as the app's own key label.
const chordName = (b: string) => ({ 'Control+Period': '⌃ .', 'Control+Space': '⌃ Space' })[b] ?? label(b);
const kindName = (t: T, k: Kind) => t(`settings.keys.kind_${k}` as Key);
const isPrefixKind = (k: Kind) => k === 'project' || k === 'session';

/** One key as a cap: the prefix chip's chord, then the key that follows it. */
function Chords({ t, bindings, id }: { t: T; bindings: Bindings; id: string }) {
  const binding = bindings[id]?.[0] ?? '';
  if (!binding) return <span className="cap-k">{t('settings.keys.none')}</span>;
  if (!binding.startsWith('prefix ')) return <span className="cap-k">{label(binding)}</span>;
  return (
    <span className="kt">
      {(bindings.prefix ?? []).map((p, i) => (
        <span key={p} className="kt">
          {i > 0 && <span className="then">{t('settings.kbd.or')}</span>}
          <span className="cap-k ui">{chordName(p)}</span>
        </span>
      ))}
      <span className="then">{t('settings.kbd.then')}</span>
      <span className="cap-k">{label(binding.slice(7)).toUpperCase()}</span>
    </span>
  );
}

export function HintsSection({ t, settings, update }: { t: T; settings: Settings; update: (patch: Partial<Settings>) => void }) {
  const alpha = useHintAlphabet(t, settings, update);
  const { hk, draft, refused, save, setDraft, setRefused } = alpha;
  const bindings = merge(settings.bindings);
  const [view, setView] = useState<PreviewView>(IDLE);
  const [area, setArea] = useState<Region | null>(null);
  const [recording, setRecording] = useState<Kind | null>(null);
  // A message that is not an error: a swap of two kind keys, or a key that starts labels and cannot be a letter.
  const [note, setNote] = useState('');
  // The prefix refusal shows in the prefix card, next to the choice that caused it.
  const [prefixMsg, setPrefixMsg] = useState('');
  const say = (text: string) => (setRefused(''), setPrefixMsg(''), setNote(text));
  const usable = effectiveAlphabet(hk);
  const regionOf = (code: string) => AREAS.find((r) => usable.includes(code) && (REGIONS[r] as readonly string[]).includes(code));
  // The default alphabet reads each region in the table's order; a custom one in the person's order (hintLabels.regionKeys).
  const inArea = (code: string, r: Region) => usable.includes(code) && (REGIONS[r] as readonly string[]).includes(code);
  const kindsAt = (code: string) => KINDS.filter((k) => hk.kinds[k] === code);
  const changed = KINDS.some((k) => hk.kinds[k] !== DEFAULT_HINT_KEYS.kinds[k]) || hk.alphabet.join('') !== DEFAULT_HINT_KEYS.alphabet.join('');

  // Recording a kind key: the next letter pressed is the key; the kind that held it takes this kind's old key.
  useEffect(() => {
    if (!recording) return;
    const end = captureKeys();
    const kind = recording;
    const onKey = (e: KeyboardEvent) => {
      if (composing(e) || ['Shift', 'Control', 'Alt', 'Meta', 'Tab'].includes(e.key) || e.code.startsWith('Shift')) return;
      // A chord such as ⌘W is no kind key: only a plain letter is.
      if (e.metaKey || e.ctrlKey || e.altKey || isModifier(e.code)) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key !== 'Escape') {
        const ch = typedKey(e);
        if (!DRAWN.has(ch)) setRefused(t('settings.keys.notKey', { key: e.key.length === 1 ? e.key : e.code }));
        else {
          const other = KINDS.find((k) => k !== kind && hk.kinds[k] === ch);
          if (save({ ...hk, kinds: { ...hk.kinds, [kind]: ch, ...(other ? { [other]: hk.kinds[kind] } : {}) } })) setNote(other ? t('settings.kbd.kindSwap', { a: kindName(t, kind), b: kindName(t, other) }) : '');
        }
      }
      setRecording(null);
      document.querySelector<HTMLElement>(`[data-kind-key="${kind}"]`)?.focus();
    };
    // WebKit does not focus a button on click, so the cap never blurs: a press outside the cap ends the recording.
    const onPointer = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest(`[data-kind-key="${kind}"]`)) setRecording(null);
    };
    window.addEventListener('keydown', onKey, true);
    window.addEventListener('pointerdown', onPointer, true);
    return () => {
      end();
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener('pointerdown', onPointer, true);
    };
  }, [recording, hk]);

  const reset = () => {
    setDraft(null);
    say('');
    setView(IDLE);
    update({ hintKeys: DEFAULT_HINT_KEYS, bindings: resetHintBindings(settings.bindings) });
  };
  const toggle = (code: string) => {
    const prefixOf = KINDS.find((k) => isPrefixKind(k) && hk.kinds[k] === code);
    if (prefixOf) return say(t('settings.kbd.prefixKeyBusy', { key: code, kind: kindName(t, prefixOf) }));
    const alphabet = hk.alphabet.includes(code) ? hk.alphabet.filter((c) => c !== code) : [...hk.alphabet, code];
    if (alphabet.filter((c) => c !== hk.kinds.project && c !== hk.kinds.session).length < 2) return setRefused(t('settings.keys.twoKeys')), setNote('');
    if (save({ ...hk, alphabet })) setNote('');
  };
  const only = (k: Kind) => setView(view.only === k ? IDLE : { only: k, typed: [], hit: -1 });

  const prefixes = bindings.prefix ?? [];
  const choice = (['dot', 'space', 'both'] as const).find((c) => PREFIX_CHOICES[c].join() === prefixes.join()) ?? 'own';
  const choose = (c: keyof typeof PREFIX_CHOICES) => {
    const taken = PREFIX_CHOICES[c].flatMap((b) => conflicts(bindings, b, 'prefix'));
    if (taken.length) return setRefused(''), setNote(''), setPrefixMsg(t('settings.kbd.prefixTaken'));
    // Both is the default pair: it clears the override, so the prefix row does not read "changed".
    const { prefix: _was, ...rest } = settings.bindings;
    say('');
    update({ bindings: c === 'both' ? rest : { ...rest, prefix: [...PREFIX_CHOICES[c]] } });
  };
  const changePrefix = () => window.dispatchEvent(new Event(PREFIX_EVENT));

  const kindRow = (k: Kind) => {
    const code = hk.kinds[k];
    const prefix = isPrefixKind(k);
    const rec = recording === k;
    return (
      <div key={k} className={`kr${view.only === k ? ' on' : ''}`} data-kind={k}>
        <button type="button" className="nm" aria-pressed={view.only === k} onClick={() => only(k)}>
          {kindName(t, k)}
        </button>
        {prefix && (
          <span className="ex">
            {code}1 {code}2
          </span>
        )}
        <button
          type="button"
          className={`cap-k${rec ? ' rec' : ''}`}
          data-setting="hintKinds"
          data-kind-key={k}
          aria-label={`${t('settings.kbd.kindChange', { kind: kindName(t, k) })}: ${prefix ? '' : 'Shift+'}${code}`}
          title={t('settings.kbd.kindChange', { kind: kindName(t, k) })}
          aria-pressed={rec}
          onClick={() => (say(''), setRecording(rec ? null : k))}
          onBlur={() => rec && setRecording(null)}
        >
          {rec ? '…' : (
            <>
              {!prefix && <span className="sh">⇧</span>}
              {code}
            </>
          )}
        </button>
      </div>
    );
  };

  const name = (code: string) => {
    const ks = kindsAt(code);
    return [!ks.some(isPrefixKind) && hk.alphabet.includes(code) && t('settings.kbd.kHint'), ...ks.map((k) => t('settings.kbd.kKind', { kind: kindName(t, k) }))].filter(Boolean).join(', ');
  };
  const key = (code: string) => {
    const c = letterOf(code);
    const ks = kindsAt(c);
    const letter = hk.alphabet.includes(c) && !ks.some(isPrefixKind);
    const region = regionOf(c);
    const sel = !!view.only && hk.kinds[view.only] === c;
    return (
      <button
        key={code}
        type="button"
        className={`key${letter || ks.length ? '' : ' off'}${area && inArea(c, area) ? ' hot' : ''}${sel ? ' sel' : ''}`}
        data-code={code}
        data-used={ks.length ? 'kind' : letter ? 'letter' : undefined}
        data-region={region}
        aria-label={`${c}${name(c) ? `: ${name(c)}` : ''}`}
        title={name(c) || undefined}
        onClick={() => toggle(c)}
      >
        <span className="g">{c}</span>
        <span className="ds" aria-hidden>
          {letter && <i className="dot" data-type="index" />}
          {ks.length > 0 && <i className="dot k" data-type={ks.some(isPrefixKind) ? 'kind' : 'filter'} />}
        </span>
      </button>
    );
  };

  const status = refused ? { text: refused, err: true } : { text: note, err: false };
  return (
    <div className="hints-set">
      <section aria-label={t('settings.hints')} className="hk-hints">
        <Sec id="h-hints-what" title={t('settings.kbd.hintsHead')}>
          <Row
            label={t('settings.kbd.prefixRow')}
            desc={t('settings.kbd.prefixDesc')}
            reset={<Reset t={t} label={t('settings.kbd.prefixRow')} show={choice !== 'both'} run={() => choose('both')} />}
            control={
              <span className="kt">
                <Seg
                  name="hint-prefix"
                  label={t('settings.kbd.prefixRow')}
                  value={choice === 'own' ? null : choice}
                  options={(['dot', 'space', 'both'] as const).map((c) => [c, c === 'both' ? t('settings.kbd.prefixBoth') : chordName(PREFIX_CHOICES[c][0])])}
                  onChange={choose}
                />
                {choice === 'own' && prefixes.map((p) => <span key={p} className="cap-k ui">{chordName(p)}</span>)}
                <button type="button" className="btn" onClick={changePrefix}>
                  {t('settings.kbd.changeBtn')}
                </button>
              </span>
            }
          />
          {prefixMsg && (
            <p className="hk-msg err" role="alert">
              {prefixMsg}
            </p>
          )}
          <Row label={t('settings.kbd.showHints')} desc={t('settings.kbd.showHintsDesc')} control={<Chords t={t} bindings={bindings} id="hints.show" />} />
          <Row label={t('settings.kbd.copyHints')} desc={t('settings.kbd.copyHintsDesc')} control={<Chords t={t} bindings={bindings} id="hints.copy" />} />
          <HintPreview t={t} keys={hk} view={view} onView={setView} />
        </Sec>
        <Sec
          id="h-hints-kinds"
          title={t('settings.keys.kindKeys')}
          action={<Reset t={t} label={t('settings.keys.kindKeys')} show={KINDS.some((k) => hk.kinds[k] !== DEFAULT_HINT_KEYS.kinds[k])} run={() => (say(''), save({ ...hk, kinds: DEFAULT_HINT_KEYS.kinds }))} />}
        >
          <p className="kg">{t('settings.kbd.kindGroupLabel')}</p>
          <div className="kl">{(['project', 'session'] as const).map(kindRow)}</div>
          <p className="kg ruled">{t('settings.kbd.kindGroupFilter')}</p>
          <div className="kl">{KINDS.slice(2).map(kindRow)}</div>
        </Sec>
        <Sec
          id="h-hints-letters"
          title={t('settings.keys.keyboard')}
          action={
            changed && (
              <button type="button" className="btn q sm" onClick={reset}>
                {t('settings.keys.reset')}
              </button>
            )
          }
        >
          <div className="map">
            <div className="map-hd">
              <HintLegend t={t} />
              <span className="mut">{t('settings.kbd.mapDesc')}</span>
            </div>
            <div className={`kb${area ? ' area' : ''}`} data-hint-skip role="group" aria-label={t('settings.keys.keyboard')}>
              {ROWS.map((row, r) => (
                <div key={r} className="kw" style={{ paddingLeft: r * 12 }}>
                  {row.map(key)}
                </div>
              ))}
            </div>
            <div className="areas" role="group" aria-label={t('settings.kbd.area')}>
              <span>{t('settings.kbd.area')}</span>
              {AREAS.map((r) => (
                <button key={r} type="button" aria-pressed={area === r} data-area={r} onClick={() => setArea(area === r ? null : r)}>
                  {t(`settings.kbd.area_${r}` as Key)}
                </button>
              ))}
            </div>
            <div className="alpha">
              <div className="alpha-hd">
                <label htmlFor="hint-alphabet">
                  <b>{t('settings.keys.alphabet')}</b>
                  <span>{t('settings.kbd.alphabetDesc')}</span>
                </label>
                <Reset t={t} label={t('settings.keys.alphabet')} show={alpha.changed} run={() => (say(''), alpha.reset())} />
              </div>
              <input
                {...PLAIN}
                id="hint-alphabet"
                aria-label={t('settings.keys.alphabet')}
                className="sinp mono"
                data-setting="hintKeys"
                spellCheck={false}
                autoComplete="off"
                value={draft ?? hk.alphabet.join('')}
                onChange={(e) => (setNote(''), alpha.type(e.target.value))}
                onKeyDown={(e) => {
                  // Esc puts the saved letters back, but never ends an IME composition, whose own Esc cancels the syllable.
                  // WebKit sends that Esc with isComposing false and keyCode 229: it must not reach the Settings close either.
                  if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
                  if (e.key !== 'Escape' || draft === null) return;
                  e.stopPropagation();
                  setDraft(null);
                  setRefused('');
                }}
                onBlur={() => (setDraft(null), setRefused(''))}
              />
              <p className={`hk-msg${status.err ? ' err' : ''}`} role={status.err ? 'alert' : 'status'}>
                {status.text}
              </p>
            </div>
          </div>
        </Sec>
      </section>
    </div>
  );
}
