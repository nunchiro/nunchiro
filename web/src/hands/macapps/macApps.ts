// The sealed Mac app settings as the window shows them (crates/nunchiro-core/src/hands/policy.rs). Every change goes to
// the core, which answers with the whole page as it is now: nothing here guesses what a change did.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../../api';
import { rawError } from '../../errors';
import type { HandsProfile, MacAppChange } from '../../wire/hands.gen';
import { sendHands } from '../send';

export type MacAppLease = { lease_id: string; session_id: string; ops_left: number; ops_total: number; bot?: string | null };
export type MacApp = {
  bundle_id: string;
  name: string;
  maker?: string | null;
  /** A browser or a web-based app: it goes up to Smooth. */
  web: boolean;
  profile: HandsProfile;
  read_text: boolean;
  bots: { bot: string; auto: boolean }[];
  rules: { id: string; name: string }[];
  leases: MacAppLease[];
};
/** What a file whose seal does not verify says. Nothing in it counts until the owner confirms it. */
export type Claim = { digest: string; profiles: { app: string; profile: HandsProfile }[]; bots: { app: string; bot: string }[]; rules: { app: string; name: string }[]; read_text: { app: string }[] };
export type MacAppsPage = { standing: 'sealed' | 'confirm' | 'unavailable'; claim: Claim | null; apps: MacApp[]; bots: { id: string; hands: boolean }[] };
export type Change = MacAppChange;

const LIVE_MS = 2_000;
const IDLE_MS = 6_000;

type PageOp = 'hands_mac_apps' | 'hands_mac_app_change' | 'hands_running_apps' | 'hands_mac_app_icon';
type EndOp = 'hands_lease_revoke' | 'hands_app_revoke';

const ask = (core: CoreClient, op: PageOp, payload?: Record<string, unknown>) =>
  sendHands(core, op, payload).then((r) => (r as unknown as { data: unknown }).data);

export const runningApps = (core: CoreClient) => ask(core, 'hands_running_apps').then((d) => (d as { running: { bundle_id: string; name: string }[] }).running);

/** The page, read again while it is open, and the one way to change it. `change` answers whether the core took it. */
/** A bot's page asks Settings > Mac apps to open on that bot: read once, when the section is next drawn. */
let wantedBot = '';
export const wantBot = (id: string) => void (wantedBot = id);
export const takeWantedBot = () => {
  const id = wantedBot;
  wantedBot = '';
  return id;
};

export function useMacApps(core: CoreClient) {
  const [page, setPage] = useState<MacAppsPage | null>(null);
  const [error, setError] = useState('');
  const live = useRef(true);
  // An answer to a question asked before the last change would put the old page back.
  const turn = useRef(0);
  const read = useCallback(() => {
    const mine = turn.current;
    return ask(core, 'hands_mac_apps').then(
      (d) => void (live.current && mine === turn.current && (setPage(d as MacAppsPage), setError(''))),
      (e) => void (live.current && mine === turn.current && setError(rawError(e))),
    );
  }, [core]);
  const run = useCallback(async (work: () => Promise<unknown>) => {
    const mine = ++turn.current;
    try {
      const d = await work();
      if (live.current && mine === turn.current) (setPage(d as MacAppsPage), setError(''));
      return true;
    } catch (e) {
      if (live.current) setError(rawError(e));
      return false;
    }
  }, []);
  const change = useCallback((c: Change) => run(() => ask(core, 'hands_mac_app_change', { change: c })), [core, run]);
  /** An older door that answers no page: the page is read after it. */
  const act = useCallback((op: EndOp, payload: Record<string, unknown>) => run(() => sendHands(core, op, payload).then(() => ask(core, 'hands_mac_apps'))), [core, run]);
  const working = !!page?.apps.some((a) => a.leases.length);
  useEffect(() => {
    live.current = true;
    void read();
    return () => void (live.current = false);
  }, [read]);
  useEffect(() => {
    const tick = setInterval(() => !document.hidden && void read(), working ? LIVE_MS : IDLE_MS);
    return () => clearInterval(tick);
  }, [read, working]);
  return { page, error, read, change, act };
}

const icons = new Map<string, Promise<string | null>>();
/** The app's own icon as a data URL. An app that had none is asked again the next time it is drawn. */
export function appIcon(core: CoreClient, bundle: string): Promise<string | null> {
  const known = icons.get(bundle);
  if (known) return known;
  const asked = ask(core, 'hands_mac_app_icon', { bundle_id: bundle }).then(
    (d) => ((b64) => (b64 ? `data:image/png;base64,${b64}` : null))((d as { icon?: string | null }).icon),
    () => null,
  );
  icons.set(bundle, asked);
  void asked.then((url) => url || icons.delete(bundle));
  return asked;
}
