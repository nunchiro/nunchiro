// Leaf event bus for opening the Board modal directly on its Activity or Conversation panel.
export type BoardPanelRequest = { kind: 'act' | 'conv'; project?: string | null };
export const BOARD_PANEL = 'nunchiro:board-panel';
let requestedPanel: BoardPanelRequest | null = null;

/** Opens the Board modal on its Activity or Conversation panel (optionally scoped to `project`). */
export function openBoardPanel(kind: 'act' | 'conv', project?: string | null) {
  requestedPanel = { kind, project };
  window.dispatchEvent(new Event(BOARD_PANEL));
}

export function takeBoardPanel(): BoardPanelRequest | null {
  const next = requestedPanel;
  requestedPanel = null;
  return next;
}
