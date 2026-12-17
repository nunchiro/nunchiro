// The window's side of the saved sign-ins. The owner types a password into a window of Nunchiro Hands, so only names and
// ids come back to this page (crates/nunchiro-core/src/hands/vault.rs).
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { askOf } from '../ask/asks';
import { plain } from '../chat/pending';
import type { T } from '../i18n';
import type { Decision } from '../types';
import type { VaultItem, VerifiedPlace } from '../wire/hands.gen';
import { sendHands } from './send';

/** How often the window of Nunchiro Hands is asked whether the owner is done. */
const SHEET_MS = 1000;
/** A sign-in was saved: an open card reads its list again. */
const SAVED = 'nunchiro:vault-saved';

type Sheet = { sheet: string; state: string; item?: VaultItem };

/** The app a sign-in or fill card is about, on this Mac only; undefined for any other card. */
export function secretPlace(d: Decision): VerifiedPlace | undefined {
  const o = d.owner;
  return (o?.type === 'hands_handoff' || o?.type === 'hands_fill') && !askOf(d.id)?.mac ? o.place : undefined;
}

export const fetchVault = (core: CoreClient, card?: string) =>
  sendHands(core, 'hands_vault_list', card ? { card_id: card } : {}).then((r) => (r as unknown as { items: VaultItem[] }).items);

export const itemName = (i: VaultItem) => plain(i.label || i.app_bundle_id);

/** What goes into the message box: the app, which the agent named itself. The owner's name for the sign-in and its id are of
 *  no use to the agent, so they stay here. */
export const secretChip = (t: T, i: VaultItem, d: Decision) => {
  const place = secretPlace(d);
  return t(i.has_password ? 'hands.secret.chip' : 'hands.secret.chipCode', { app: plain(place?.app_name || place?.bundle_id || i.app_bundle_id) });
};

/** The key of a code as a page shows it, in groups: groups of one length, all capitals, or letters and digits in one group.
 *  A sentence has none of these. */
function groupedKey(word: string) {
  const groups = word.replace(/[\s=-]+$/, '').split(/[\s-]+/);
  if (groups.length < 2 || groups.join('').length < 16 || !groups.every((g) => /^[a-z2-7]+$/i.test(g))) return false;
  const size = groups[0]!.length;
  const even = groups.every((g, i) => g.length === size || (i === groups.length - 1 && g.length < size));
  return even || word === word.toUpperCase() || groups.some((g) => /[a-z]/i.test(g) && /\d/.test(g));
}

/** One word that could be a password or a code, or the key of a code. A web address and a mail address are what people
 *  paste next to a sign-in. */
export function looksSecret(text: string) {
  const word = text.trim();
  if (/^otpauth:/i.test(word) || groupedKey(word)) return true;
  if (/^\d{3,4}[ -]\d{3,4}$/.test(word)) return true; // a code as an authenticator app shows it
  return word.length >= 4 && !/\s/.test(word) && !/^https?:\/\/[^@]+$/i.test(word) && !/^[^@:/]+@[a-z0-9.-]+\.[a-z]{2,}$/i.test(word);
}

/** Opens the window for a password and waits for it. `done` gets the name of what the owner gave. */
export function useSecretSheet(core: CoreClient, d: Decision, done: (item: VaultItem) => void, fail: (e: unknown) => void) {
  const [open, setOpen] = useState(false);
  const turn = useRef(0);
  useEffect(() => () => void turn.current++, []);
  const start = async () => {
    const mine = ++turn.current;
    setOpen(true);
    try {
      const target = { session_id: d.session_id, bundle_id: secretPlace(d)?.bundle_id };
      let now = (await sendHands(core, 'hands_secret_sheet', target)) as unknown as Sheet;
      while (now.state === 'open' && mine === turn.current) {
        await new Promise((r) => setTimeout(r, SHEET_MS));
        if (mine !== turn.current) return;
        now = (await sendHands(core, 'hands_secret_sheet_state', { sheet: now.sheet })) as unknown as Sheet;
      }
      if (!now.item || mine !== turn.current) return;
      window.dispatchEvent(new Event(SAVED));
      done(now.item);
    } catch (e) {
      if (mine === turn.current) fail(e);
    } finally {
      if (mine === turn.current) setOpen(false);
    }
  };
  return { open, start: () => void start() };
}

/** The sign-ins that are good for `card`: null until they are read. `on` false: not read at all. */
export function useCardVault(core: CoreClient, card: string, on: boolean, fail: (e: unknown) => void) {
  const [items, setItems] = useState<VaultItem[] | null>(null);
  const failed = useRef(fail);
  failed.current = fail;
  useEffect(() => {
    if (!on) return;
    let live = true;
    const read = () => void fetchVault(core, card).then((i) => live && setItems(i), (e) => live && failed.current(e));
    read();
    window.addEventListener(SAVED, read);
    return () => {
      live = false;
      window.removeEventListener(SAVED, read);
    };
  }, [core, card, on]);
  return items;
}
