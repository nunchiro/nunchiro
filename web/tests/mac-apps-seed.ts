// The Mac apps page as the core answers it (crates/nunchiro-core/src/hands/policy.rs), held here so a spec can drive it
// without the helper or the login keychain: those have their own tests (crates/nunchiro-core/src/server/hands_autonomy_tests.rs).
import type { Page } from '@playwright/test';
import type { MacApp, MacAppsPage } from '../src/hands/macapps/macApps';
import type { MacAppChange } from '../src/wire/hands.gen';

type Request = { op: string; [k: string]: unknown };
type Frame = { id: number; request?: Request };
export const NOTES = 'com.apple.Notes';
export const KEYNOTE = 'com.apple.iWork.Keynote';
export const SLACK = 'com.tinyspeck.slackmacgap';
/** One pixel: an icon that decodes. */
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';

const app = (bundle_id: string, name: string, maker: string, more: Partial<MacApp>): MacApp => ({ bundle_id, name, maker, web: false, profile: 'careful', read_text: false, bots: [], rules: [], leases: [], ...more });
export const LIVE = { lease_id: 'l1', session_id: 's1', ops_left: 288, ops_total: 300, bot: 'bot-nova' };
export const macApps = (): MacAppsPage => ({
  standing: 'sealed',
  claim: null,
  apps: [
    app(NOTES, 'Notes', 'Apple Inc.', { profile: 'smooth', read_text: true, bots: [{ bot: 'bot-nova', auto: true }, { bot: 'bot-chief', auto: false }], rules: [{ id: 'r1', name: 'New Note' }, { id: 'r2', name: 'Add to Folder' }], leases: [LIVE] }),
    app('com.apple.iCal', 'Calendar', 'Apple Inc.', { bots: [{ bot: 'bot-chief', auto: true }] }),
    app(KEYNOTE, 'Keynote', 'Apple Inc.', { profile: 'trusted_app', read_text: true, bots: [{ bot: 'bot-nova', auto: true }], rules: [{ id: 'r3', name: 'Duplicate Slide' }] }),
    app(SLACK, 'Slack', 'Slack Technologies', { web: true, bots: [{ bot: 'bot-nova', auto: false }] }),
  ],
  bots: [{ id: 'bot-nova', hands: true }, { id: 'bot-chief', hands: true }, { id: 'bot-clerk', hands: true }, { id: 'bot-plain', hands: false }],
});
/** The roster those ids belong to (`mates`, leader-990.ts). */
export const ROSTER = [
  { id: 'bot-nova', name: 'Nova', job: 'Home chief of staff', lead: true },
  { id: 'bot-chief', name: 'Morning-Chief', job: 'Morning brief' },
  { id: 'bot-clerk', name: 'Receipts-Clerk', job: 'Sorts receipts' },
  { id: 'bot-plain', name: 'Plain', job: 'Writes release notes' },
];

function changed(page: MacAppsPage, c: MacAppChange) {
  const at = 'bundle_id' in c ? page.apps.find((a) => a.bundle_id === c.bundle_id) : undefined;
  if (c.kind === 'profile') at!.profile = c.profile;
  else if (c.kind === 'read_text') at!.read_text = c.on;
  else if (c.kind === 'bot') {
    const was = at!.bots.findIndex((b) => b.bot === c.bot);
    if (c.start === 'remove') (at!.bots.splice(was, 1), (at!.leases = at!.leases.filter((l) => l.bot !== c.bot)));
    else if (was < 0) at!.bots.push({ bot: c.bot, auto: c.start === 'auto' });
    else at!.bots[was] = { bot: c.bot, auto: c.start === 'auto' };
  } else if (c.kind === 'forget') for (const a of page.apps) a.rules = a.rules.filter((r) => r.id !== c.rule_id);
  else if (c.kind === 'add') page.apps.push(app(c.bundle_id, 'TextEdit', 'Apple Inc.', {}));
  else (page.standing = 'sealed', (page.claim = null));
}

/** Answers every Mac apps request from `page` and keeps what was asked. Anything `refuse` names is refused. */
export async function macAppsCore(window: Page, page: MacAppsPage, more: { refuse?: string; reply?: (r: Request) => object | undefined; daily?: (digest: { receipts?: object[] }) => void } = {}) {
  const sent: Request[] = [];
  /** Every request of the window, in the order it was asked. */
  const ops: string[] = [];
  const reply = (r: Request): object | undefined => {
    const data = (d: unknown) => ({ Ok: { type: 'hands_mac_apps', data: structuredClone(d) } });
    if (r.op === 'hands_mac_apps') return data(page);
    if (r.op === 'hands_mac_app_icon') return data({ icon: r.bundle_id === KEYNOTE ? null : PNG });
    if (r.op === 'hands_running_apps') return data({ running: [{ bundle_id: 'com.apple.TextEdit', name: 'TextEdit' }] });
    if (r.op === more.refuse) return { Err: 'hands_effect_blocked: refused for the test' };
    if (r.op === 'hands_mac_app_change') return (changed(page, r.change as MacAppChange), data(page));
    if (r.op === 'hands_lease_revoke') return (page.apps.forEach((a) => (a.leases = a.leases.filter((l) => l.lease_id !== r.lease_id))), { Ok: { type: 'hands_ack' } });
    if (r.op === 'hands_app_revoke') return ((page.apps = page.apps.filter((a) => a.bundle_id !== r.bundle_id)), { Ok: { type: 'hands_ack' } });
    return more.reply?.(r);
  };
  await window.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      if (f?.request) ops.push(f.request.op);
      const response = f?.request && reply(f.request);
      if (response) sent.push(f!.request!);
      if (!response) return server.send(m);
      ws.send(JSON.stringify({ id: f!.id, response }));
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' && more.daily ? JSON.parse(m) : null;
      if (msg?.response?.Ok?.type !== 'daily') return ws.send(m);
      more.daily!(msg.response.Ok.digest);
      ws.send(JSON.stringify(msg));
    });
  });
  const changes = () => sent.filter((r) => r.op === 'hands_mac_app_change').map((r) => r.change);
  return { sent, ops, changes };
}
