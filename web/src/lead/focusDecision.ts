/** Brings a question's card in Decisions into view and gives it the focus (not its yes). The card is drawn after the sidebar opens. */
export function focusDecision(id: string) {
  requestAnimationFrame(() => requestAnimationFrame(() => {
    const card = document.querySelector<HTMLElement>(`.dw [data-item="${CSS.escape(id)}"]`);
    if (!card) return;
    card.tabIndex = -1;
    card.scrollIntoView({ block: 'nearest' });
    card.focus();
  }));
}
