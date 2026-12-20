// The two places the main bot's role title is chosen: a chip beside its name on its Bot page, and the first-run naming
// step's usual titles with a field for one's own.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { imeKey } from '../keys';
import { PLAIN } from '../plainText';
import { setChiefTitle, TITLE_MAX, useChiefTitle } from './chiefTitle';
import './bots.css';

/** The title as a field: Enter or leaving it keeps what is typed, Escape puts the kept one back. `done(true)`: a key
 *  ended the edit, so the focus has somewhere to go back to. */
function TitleField({ t, title, className, autoFocus, done }: { t: T; title: string; className: string; autoFocus?: boolean; done?: (byKey: boolean) => void }) {
  const [text, setText] = useState(title);
  useEffect(() => setText(title), [title]);
  // A field removed by Enter or Escape blurs on its way out: that blur must not keep what Escape refused.
  const ended = useRef(false);
  const end = (keep: boolean, byKey: boolean) => {
    if (keep) setChiefTitle(t, text);
    setText(keep ? text.trim() || t('bots.seat.chief') : title);
    done?.(byKey);
  };
  const key = (e: KeyboardEvent<HTMLInputElement>) => {
    // A composing Escape stops here: the window behind knows only `isComposing` and would close.
    if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
    if (e.key !== 'Enter' && e.key !== 'Escape') return;
    // Escape with nothing changed and no edit to leave is the window's own.
    if (e.key === 'Escape' && !done && text === title) return;
    e.preventDefault(); // Enter in the naming step's form does not send it
    e.stopPropagation();
    ended.current = !!done;
    end(e.key === 'Enter', true);
  };
  return (
    <input
      {...PLAIN}
      className={className}
      aria-label={t('bots.role.label')}
      value={text}
      maxLength={TITLE_MAX}
      autoFocus={autoFocus}
      onFocus={(e) => ((ended.current = false), e.currentTarget.select())}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => !ended.current && end(text !== title, false)}
      onKeyDown={key}
    />
  );
}

/** Beside the chief's name: the title as its seat badge; a press edits it where it is. */
export function ChiefTitleChip({ t }: { t: T }) {
  const title = useChiefTitle(t);
  const [edit, setEdit] = useState(false);
  const chip = useRef<HTMLButtonElement>(null);
  const back = useRef(false);
  useEffect(() => void (!edit && back.current && ((back.current = false), chip.current?.focus())), [edit]);
  if (edit) return <TitleField t={t} title={title} className="sinp bot-role" autoFocus done={(byKey) => ((back.current = byKey), setEdit(false))} />;
  const tip = t('bots.role.editTip');
  return (
    <button type="button" ref={chip} className="bot-seat bot-role-chip" data-seat="chief" data-chief-title aria-label={`${t('bots.role.label')}: ${title}`} title={tip} data-tip={tip} onClick={() => setEdit(true)} onBlur={() => (back.current = false)}>
      {title}
      <Icon name="pencil" size={11} />
    </button>
  );
}

/** First-run naming step: the usual titles, or one's own. */
export function ChiefTitlePick({ t, titled = false }: { t: T; titled?: boolean }) {
  const title = useChiefTitle(t);
  const usual = [t('bots.seat.chief'), t('bots.role.lead'), t('bots.role.partner'), t('bots.role.manager')];
  return (
    <span className="bot-role-pick" data-chief-pick role="group" aria-label={t('bots.role.label')}>
      {usual.map((word) => (
        <button type="button" key={word} className="btn sm" aria-label={word} aria-pressed={title === word} onClick={() => setChiefTitle(t, word)}>
          {titled && title === word ? <Icon name="check" size={14} /> : word}
        </button>
      ))}
      <TitleField t={t} title={title} className="sinp bot-role" />
    </span>
  );
}
