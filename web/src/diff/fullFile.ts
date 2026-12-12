// Pure helpers for the redesigned Diff panel: full-file context overlay, tracked vs untracked partitioning, and diff signatures.
import type { Change } from './Diff';
import type { DiffLine } from './patch';

/** Signature of a changed file entry; changes whenever git status, rename source, line counts, or stat stamp change. */
export const changeSignature = (f: Change): string =>
  `${f.status}\u0000${f.old_path ?? ''}\u0000${f.additions ?? ''}\u0000${f.deletions ?? ''}\u0000${f.stamp ?? ''}`;

/** Splits changed files into tracked changes and collapsible untracked noise.
 *  When a repo has ONLY untracked files (e.g. an empty repository), keeps them in `primary` so the view is never empty. */
export function partitionFiles(files: Change[]): { primary: Change[]; local: Change[] } {
  const tracked: Change[] = [];
  const untracked: Change[] = [];
  for (const f of files) {
    if (f.status === '?') untracked.push(f);
    else tracked.push(f);
  }
  if (!tracked.length && untracked.length) return { primary: untracked, local: [] };
  return { primary: tracked, local: untracked };
}

/** Overlays parsed unified-diff hunks onto the full current file text so every line of the file is shown in place
 *  with added lines highlighted green and deleted lines shown inline at their exact anchor positions. */
export function mergeFullFileWithPatch(fullText: string, patchLines: DiffLine[]): DiffLine[] {
  const raw = fullText.split('\n');
  if (raw.length > 0 && raw[raw.length - 1] === '') raw.pop();

  const added = new Set<number>();
  const deletedBefore = new Map<number, DiffLine[]>();
  const oldAtNew = new Map<number, number>();
  // Track net line delta (adds - dels) after each hunk so unchanged lines outside hunks get accurate old line numbers.
  const hunks: { newEnd: number; delta: number }[] = [];

  let i = 0;
  let runningDelta = 0;
  while (i < patchLines.length) {
    const l = patchLines[i];
    if (l.kind === 'hunk') {
      const m = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(l.text);
      const hunkNewStart = m ? Number(m[3]) : 1;
      const hunkOldCount = m ? (m[2] !== undefined ? Number(m[2]) : 1) : 0;
      const hunkNewCount = m ? (m[4] !== undefined ? Number(m[4]) : 1) : 0;
      i++;
      let pendingDels: DiffLine[] = [];
      let lastNew = hunkNewStart;
      while (i < patchLines.length && patchLines[i].kind !== 'hunk') {
        const cur = patchLines[i++];
        if (cur.kind === 'note') continue;
        if (cur.kind === 'del') {
          pendingDels.push(cur);
        } else {
          const newNo = cur.newNumber ?? lastNew;
          if (pendingDels.length) {
            const list = deletedBefore.get(newNo) ?? [];
            list.push(...pendingDels);
            deletedBefore.set(newNo, list);
            pendingDels = [];
          }
          if (cur.kind === 'add') added.add(newNo);
          else if (cur.oldNumber !== null) oldAtNew.set(newNo, cur.oldNumber);
          lastNew = newNo + 1;
        }
      }
      if (pendingDels.length) {
        const anchor = Math.max(1, lastNew);
        const list = deletedBefore.get(anchor) ?? [];
        list.push(...pendingDels);
        deletedBefore.set(anchor, list);
      }
      runningDelta += hunkNewCount - hunkOldCount;
      hunks.push({ newEnd: hunkNewStart + hunkNewCount - 1, delta: runningDelta });
    } else {
      i++;
    }
  }

  const out: DiffLine[] = [];
  let hi = 0;
  let delta = 0;
  for (let n = 1; n <= raw.length; n++) {
    while (hi < hunks.length && n > hunks[hi].newEnd) delta = hunks[hi++].delta;
    const dels = deletedBefore.get(n);
    if (dels) out.push(...dels);
    if (added.has(n)) {
      out.push({ kind: 'add', oldNumber: null, newNumber: n, text: raw[n - 1] });
    } else {
      const oldNo = oldAtNew.get(n) ?? Math.max(1, n - delta);
      out.push({ kind: 'context', oldNumber: oldNo, newNumber: n, text: raw[n - 1] });
    }
  }
  for (const [anchor, dels] of [...deletedBefore.entries()].sort((a, b) => a[0] - b[0])) {
    if (anchor > raw.length) out.push(...dels);
  }
  return out;
}
