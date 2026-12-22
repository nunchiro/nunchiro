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
      <button type="button" className="wbtn" data-act="edit" data-tip={esc ? t('chat.held.editTip') : edit} aria-label={name(edit)} disabled={disabled} onClick={(e) => onEdit(e.currentTarget)}>
        <Icon name="pencil" size={14} />
      </button>
      <button type="button" className="wbtn" data-act="delete" data-tip={del} aria-label={name(del)} disabled={disabled} onClick={(e) => onDelete(e.currentTarget)}>
        <Icon name="x-circle" size={14} />
      </button>
    </span>
  );
}

/** Called before a Delete: the result moves the keyboard to the next Delete that works, or the box, once the pressed row is gone (a row
 *  that leaves moves the ones above it, and a tooltip already shown there would stay behind). */
export function keepPlace(button: HTMLButtonElement): () => void {
  if (document.activeElement !== button) return () => {};
  const composer = button.closest('.composer');
  const all = [...(composer?.querySelectorAll<HTMLButtonElement>('[data-act="delete"]') ?? [])];
  const at = all.indexOf(button);
  const near = [...all.slice(at + 1), ...all.slice(0, at).reverse()];
  const place = (frames = 120) => {
    if (button.isConnected && frames) return void requestAnimationFrame(() => place(frames - 1));
    if (document.activeElement !== button && document.activeElement !== document.body) return; // he went elsewhere meanwhile
    (near.find((b) => b.isConnected && !b.disabled) ?? composer?.querySelector<HTMLElement>('.cbox textarea:not(.hoff-edit)'))?.focus();
  };
  return place;
}
