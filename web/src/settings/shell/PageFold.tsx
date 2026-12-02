// Phase 3 (settings shell): one hosted page as a fold. The header is one line: the page's name, its current values on the
// right and a chevron. Opened, the page's own component draws below it, whole and unchanged, with its summary line and
// header actions in the fold's head (the ActionsSlot and SummarySlot the page already draws into).
import { useEffect, useState, type ReactNode } from 'react';
import { Icon } from '../../icons/Icon';
import { ActionsSlot, SummarySlot } from './PageActions';
import { NavIcon } from './NavIcon';
import './fold.css';

/** The last summary line each page drew, so a closed fold still shows the values it had when it was open. */
const lastSummary = new Map<string, string>();

interface Props {
  page: string;
  title: string;
  description?: string;
  open: boolean;
  /** The page Settings last showed: its header carries aria-current. */
  current: boolean;
  onToggle: () => void;
  children: ReactNode;
}

export function PageFold({ page, title, description, open, current, onToggle, children }: Props) {
  const [sum, setSum] = useState<HTMLElement | null>(null);
  const [acts, setActs] = useState<HTMLElement | null>(null);
  const [cached, setCached] = useState(lastSummary.get(page) ?? '');
  // The page draws its summary after it loads: read the slot as it changes, keep the text for the closed header.
  useEffect(() => {
    if (!sum) return;
    const read = () => {
      const text = sum.textContent?.trim();
      if (text) (lastSummary.set(page, text), setCached(text));
    };
    read();
    const watch = new MutationObserver(read);
    watch.observe(sum, { childList: true, subtree: true, characterData: true });
    return () => watch.disconnect();
  }, [sum, page]);
  const body = `spage-${page}`;
  return (
    <div className="sfold" data-page-host={page} data-open={open ? '' : undefined}>
      <button type="button" id={`snav-${page}`} className="sfoldhd" data-page={page} aria-expanded={open} aria-controls={open ? body : undefined} aria-current={current ? 'page' : undefined} onClick={onToggle}>
        <NavIcon page={page} />
        <span className="sfoldtt">{title}</span>
        {open ? <span className="sfoldval ssum" ref={setSum} /> : <span className="sfoldval">{cached}</span>}
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={14} />
      </button>
      {open && (
        <div className="sfoldbody" id={body} role="group" aria-labelledby={`snav-${page}`}>
          {(description || acts) && (
            <div className="sfoldtop">
              {description && <p>{description}</p>}
              <div className="acts" ref={setActs} />
            </div>
          )}
          <ActionsSlot.Provider value={acts}>
            <SummarySlot.Provider value={sum}>
              <div className="sbody">{children}</div>
            </SummarySlot.Provider>
          </ActionsSlot.Provider>
        </div>
      )}
    </div>
  );
}
