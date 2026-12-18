// OD28-01e: the Inspector's target bar (the session shown, its pin, the wide-window switch) and a split pane's ⓘ.
// English only until the one translation pass (ticket 281).
declare module '../index' {
  interface AreaKeys {
    'inspector.target.label': true;
    'inspector.target.pin': true;
    'inspector.target.unpin': true;
    'inspector.target.gone': true;
    'inspector.target.auto': true;
    'inspector.target.autoShort': true;
    'inspector.target.autoTip': true;
    'inspector.splitOpen': true;
  }
}

export const en = {
  'inspector.target.label': "Session shown",
  'inspector.target.pin': "Keep showing {name}",
  'inspector.target.unpin': "Unpin: follow the session in focus",
  'inspector.target.gone': "Pinned session is gone",
  'inspector.target.auto': "Open on wide windows",
  'inspector.target.autoShort': "Auto",
  'inspector.target.autoTip': "Open the Inspector by itself when the window is {px} px or wider and nothing else is open on its side",
  'inspector.splitOpen': "Show {name} in the Inspector",
};
