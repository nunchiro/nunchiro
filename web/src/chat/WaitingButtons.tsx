// Edit and Delete of a waiting message, as icons: a row the core holds, the first message held in the window, and the
// window's own list. The tooltip (Tooltip.tsx `data-tip`) shows on hover and on keyboard focus.
import { Icon } from '../icons/Icon';
import type { T } from '../i18n';

type Press = (button: HTMLButtonElement) => void;
/** `name` wraps an action's word for the accessible name (the list's "1 Edit"). `esc`: Esc in the box does this Edit. */
export function WaitingButtons({ t, name = (word) => word, esc, disabled, onEdit, onDelete }: { t: T; name?: (word: string) => string; esc?: boolean; disabled?: boolean; onEdit: Press; onDelete: Press }) {
  const [edit, del] = [t('composer.queue.edit'), t('composer.queue.remove')];
  return (
    <span className="wacts">
      <button type="button" className="wact" data-act="edit" data-tip={esc ? t('chat.held.editTip') : edit} aria-label={name(edit)} disabled={disabled} onClick={(e) => onEdit(e.currentTarget)}>
        <Icon name="pencil" size={14} />
      </button>
      <button type="button" className="wact" data-act="delete" data-tip={del} aria-label={name(del)} disabled={disabled} onClick={(e) => onDelete(e.currentTarget)}>
        <Icon name="x-circle" size={14} />
      </button>
    </span>
  );
}

/** Called before a Delete: the result moves the keyboard to the next Delete, or the box, once the pressed row is gone (a row
 *  that leaves moves the ones above it, and a tooltip already shown there would stay behind). */
export function keepPlace(button: HTMLButtonElement): () => void {
  if (document.activeElement !== button) return () => {};
  const composer = button.closest('.composer');
  const all = [...(composer?.querySelectorAll<HTMLElement>('[data-act="delete"]') ?? [])];
  const next = all[all.indexOf(button) + 1] ?? all[all.indexOf(button) - 1];
  const place = (frames = 120) => {
    if (button.isConnected && frames) return void requestAnimationFrame(() => place(frames - 1));
    if (document.activeElement !== button && document.activeElement !== document.body) return; // he went elsewhere meanwhile
    (next?.isConnected ? next : composer?.querySelector<HTMLElement>('.cbox textarea:not(.hoff-edit)'))?.focus();
  };
  return place;
}
