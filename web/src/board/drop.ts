// Drop position maths lifted from bb `plugins/tasks/views/board/drop-position.ts`, commit 5e1acd7
// (https://github.com/get-bb/bb). Changed by Nunchiro: task ids are card keys; bb's status list and
// status-keyed applyBoardMove are not lifted (board columns come from the core).
// MIT License
//
// Copyright (c) 2026 Michael Yong
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

interface BoardDropNeighbors {
  beforeTaskId: string | null;
  afterTaskId: string | null;
}

export function dropNeighborsForIndex(columnTaskIds: readonly string[], draggedTaskId: string, dropIndex: number): BoardDropNeighbors {
  const ids = columnTaskIds.filter((id) => id !== draggedTaskId);
  const index = Math.max(0, Math.min(dropIndex, ids.length));
  return {
    beforeTaskId: ids[index - 1] ?? null,
    afterTaskId: ids[index] ?? null,
  };
}

export function dropIndexForPointer(cardCenterYs: readonly number[], pointerY: number): number {
  let index = 0;
  for (const centerY of cardCenterYs) {
    if (pointerY > centerY) index += 1;
  }
  return index;
}

/** BRD-2: horizontal edge auto-scroll hot-zone width (px) inside the board scroll viewport. */
export const EDGE_SCROLL_ZONE = 64;
const EDGE_SCROLL_OUTER_SLOP = 24;
const EDGE_SCROLL_MIN_SPEED = 180;
const EDGE_SCROLL_MAX_SPEED = 720;

export interface ViewportBox {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

/**
 * Horizontal auto-scroll speed (px/s) while dragging near the left/right edges of `.bcols`.
 * Returns 0 when outside the 64px edge zone, vertically outside the viewport, or already at the scroll bound.
 */
export function edgeScrollVelocity(
  pointerX: number,
  pointerY: number,
  box: ViewportBox,
  scrollLeft: number,
  maxScrollLeft: number,
  zone = EDGE_SCROLL_ZONE,
): number {
  if (maxScrollLeft <= 0 || pointerY < box.top || pointerY > box.bottom) return 0;
  const distLeft = pointerX - box.left;
  if (distLeft < zone && distLeft >= -EDGE_SCROLL_OUTER_SLOP) {
    if (scrollLeft <= 0) return 0;
    const ratio = Math.min(1, Math.max(0, (zone - Math.max(0, distLeft)) / zone));
    return -(EDGE_SCROLL_MIN_SPEED + ratio * (EDGE_SCROLL_MAX_SPEED - EDGE_SCROLL_MIN_SPEED));
  }
  const distRight = box.right - pointerX;
  if (distRight < zone && distRight >= -EDGE_SCROLL_OUTER_SLOP) {
    if (scrollLeft >= maxScrollLeft - 0.5) return 0;
    const ratio = Math.min(1, Math.max(0, (zone - Math.max(0, distRight)) / zone));
    return EDGE_SCROLL_MIN_SPEED + ratio * (EDGE_SCROLL_MAX_SPEED - EDGE_SCROLL_MIN_SPEED);
  }
  return 0;
}
