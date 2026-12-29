// The weekly lessons card's data (lessons-card.spec.ts): the approved mockup's own lessons, and a proxy that answers the
// window as the core does (ledger/lessons.rs): each press names the lesson's number, each change gives it a new one.
import type { Page } from '@playwright/test';
import { icon, sidebar } from './d5b';
import { expect, openWindow, type Core } from './fixtures';

export type Lesson = { id: string; no: number; state: 'waits' | 'kept' | 'not_kept'; text: string; task: string; title: string | null; role: string; agent: string | null; at: number; evidence: string | null; explain?: { happened: string; keep: string; leave: string }; outside: string; cites: string | null; missing: boolean; note_stays: boolean };
const at = (day: number) => new Date(2026, 11, day, 12).getTime();
const lesson = (id: string, task: string, role: string, day: number, title: string, text: string, evidence: string, more: Partial<Lesson> = {}): Lesson => ({ id, no: Number(id.slice(1)), state: 'waits', text, task, title, role, agent: 'claude', at: at(day), evidence, outside: 'none', cites: null, missing: false, note_stays: false, ...more });
export const FIVE = [
  lesson('l1', 't341', 'builder', 22, 'Arrow keys in the settings menu', 'WebKit does not focus a button when you click it. In a test, focus the menu before you press keys.', 'After a click on the menu button, the arrow keys did nothing in the test. The focus was still on the page. The test passed when it moved the focus to the menu first.'),
  lesson('l2', 't338', 'reviewer', 21, 'Save the pinned projects', 'A new saved field can make an older app refuse the whole file. Test the new file with the older reader.', 'The older build refused the file that the new build wrote, because it did not know the new field. The task list stayed empty until the field was moved to its own file.', { agent: 'codex', cites: 'crates/nunchiro-core/src/ledger.rs' }),
  lesson('l3', 't335', 'builder', 20, 'Close a task while GitHub answers', 'Facts that you read before a slow call to GitHub are old after it. Read them again under the lock, just before you write.', 'The task was closed while the GitHub call ran. The write then used the old facts and opened the task again. A second read under the lock stopped this.', { agent: 'antigravity' }),
  lesson('l4', 't329', 'lead', 18, 'Hold messages during a model change', 'A message can reach an agent through the queue or directly. Check both ways, not only the queue.', 'The guard was only on the queue. A direct message still reached the agent during the model change. The review found it, not the tests.', { cites: 'crates/nunchiro-core/src/sessions/send.rs' }),
  lesson('l5', 't326', 'builder', 17, 'Repair the undo of a closed session', 'To show that a test fails on old code, export the old commit with git archive. Do not use git stash.', 'git stash took away the changes of a second agent in the same folder. An export of the old commit gave the same failed test and changed no file.', { agent: 'codex' }),
];
export const APFS = lesson('l6', 't333', 'builder', 19, 'Name a notes file', 'On a Mac, two file names that differ only in upper and lower case are normally the same file. Compare them that way.', 'The user named a file "Plan.md" while "plan.md" was there. The write replaced the first file. The agent read a web page about APFS before it proposed this lesson.', { outside: 'web' });
export const GONE = lesson('l7', 't312', 'builder', 14, 'A question that stayed open', 'Before you blame the code that detects a prompt, replay the saved conversation through the real queue.', 'Two days went into the detection code. A replay through the real queue showed that the queue dropped the answer. The detection was right.', { agent: 'antigravity', cites: 'crates/nunchiro-core/src/queue/replay_probe.rs', missing: true });
export const LONG = lesson('l8', 't318', 'reviewer', 15, 'Tests that hang after one failure', 'A test that starts a thread must also stop it when the test fails. If not, the thread stays alive and the next test waits for it. Do not take the same lock twice in one line: crates/nunchiro-core/src/sessions/registry_tick_guard_for_tests.rs shows both cases and the safe order.', 'One failed check left the thread in a loop with the lock held. Eleven later tests then waited until the time limit. When the test stopped its thread at the end, only the first test failed. In a second place, one line locked the registry two times and waited for itself, so no error was shown at all.', { agent: 'codex' });

/** The mockup's own words for the first lesson. */
export const PARTS = { happened: 'A menu ignored the arrow keys in a test, because the click did not put the focus on it.', keep: 'Agents focus the menu first in such tests.', leave: 'The same test can fail again, and an agent looks for the cause again.' };

type Req = { op: string; operation?: string; id?: string; nos?: number[]; [k: string]: unknown };
export type Mock = { sent: Req[]; lessons: Lesson[]; waiting: number; full: boolean; push: () => void; refuse?: string; hold?: Promise<void>; older?: boolean };

/** The window on a core whose week is `lessons`. `more`: how many others wait in the project. `push`: the core's next snapshot. */
export async function mock(app: Page, place: string, lessons: Lesson[], { more = 0, full = false, also = [] as string[] } = {}): Promise<Mock> {
  const m: Mock = { sent: [], lessons: lessons.map((l) => ({ ...l })), waiting: 0, full, push: () => {} };
  let no = 100;
  const week = () => ({ project: place, made: at(23), lessons: m.lessons, waiting: more + m.lessons.filter((l) => l.state === 'waits').length, full: m.full });
  const serve = (r: Req): string | null => {
    if (m.refuse) return m.refuse;
    if (r.operation === 'close' || r.operation === 'hide') {
      if (JSON.stringify(r.nos) !== JSON.stringify(m.lessons.map((l) => l.no))) return 'these lessons were changed since';
      m.lessons = [];
      return null;
    }
    const l = m.lessons.find((x) => x.id === r.id);
    if (!l || r.nos?.length !== 1 || r.nos[0] !== l.no) return 'this lesson was changed since';
    l.state = r.operation === 'keep' ? 'kept' : r.operation === 'not_keep' ? 'not_kept' : 'waits';
    l.no = no++;
    return null;
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage(async (raw) => {
      const f = typeof raw === 'string' ? JSON.parse(raw) : null;
      const r = f?.request as Req | undefined;
      if (r?.op !== 'note' || r.operation === 'list') return server.send(raw);
      m.sent.push(r);
      await m.hold;
      const err = serve(r);
      ws.send(JSON.stringify({ id: f.id, response: err ? { Err: err } : { Ok: { type: 'notes', notes: [] } } }));
      m.push();
    });
    server.onMessage((raw) => {
      if (typeof raw !== 'string' || !raw.includes('"event":"snapshot"')) return ws.send(raw);
      const base = JSON.parse(raw);
      m.push = () => ws.send(JSON.stringify({ ...base, ...(m.lessons.length && { lesson_weeks: [week(), ...also.map((project) => ({ ...week(), project }))] }) }));
      m.push();
    });
  });
  return m;
}

export const card = (app: Page) => sidebar(app, 'right').locator('[data-lessons]');
export async function openDecisions(app: Page, core?: Core) {
  await openWindow(app, {}, core);
  await icon(app, 'right', 'Decisions').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'decisions');
}
export const setWidth = (app: Page, px: number) => sidebar(app, 'right').evaluate((el, w) => (el as HTMLElement).style.setProperty('width', `${w}px`, 'important'), px);
