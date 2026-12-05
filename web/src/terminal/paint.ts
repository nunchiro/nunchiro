// Draws the rows xterm has parsed but not drawn yet, now, instead of in its next animation frame callback. writer.ts
// calls it after a small post-keystroke echo parses synchronously: the echo row is then in the DOM when its message
// task ends, so the next frame shows it instead of deferring a frame behind busy terminals' rAF work.
// xterm 6 has no public call for this: RenderService queues its dirty rows on a RenderDebouncer that draws them in
// requestAnimationFrame. Private like Terminal.tsx's cell-size read; the names survive in the shipped bundle. If a
// later xterm renames them, this does nothing and the echo draws in the frame callback, as before.

/** Maximum inclusive dirty rows to draw synchronously on an echo; wider TUI redraws stay on rAF. */
export const MAX_ECHO_PAINT_ROWS = 4;

interface Debouncer {
  _animationFrame?: number;
  _rowStart?: number;
  _rowEnd?: number;
  _innerRefresh?: () => void;
}

interface XTermInternals {
  _core?: {
    coreService?: { decPrivateModes?: { synchronizedOutput?: boolean } };
    _renderService?: { _isPaused?: boolean; _renderDebouncer?: Debouncer };
  };
}

export function paintNow(
  term: unknown,
  cancelFrame: (id: number) => void = (id) => globalThis.cancelAnimationFrame?.(id),
): boolean {
  const core = (term as XTermInternals | null | undefined)?._core;
  const rs = core?._renderService;
  const d = rs?._renderDebouncer;
  if (!d || typeof d._innerRefresh !== 'function') return false;
  if (rs?._isPaused) return false;
  if (core?.coreService?.decPrivateModes?.synchronizedOutput) return false;
  const frame = d._animationFrame;
  const start = d._rowStart;
  const end = d._rowEnd;
  if (
    frame === undefined ||
    start === undefined ||
    end === undefined ||
    end < start ||
    end - start + 1 > MAX_ECHO_PAINT_ROWS
  ) {
    return false;
  }
  // Cancel and clear the pending id before refreshing so a later frame cannot fire for nothing or wedge on error.
  cancelFrame(frame);
  d._animationFrame = undefined;
  d._innerRefresh();
  return true;
}
