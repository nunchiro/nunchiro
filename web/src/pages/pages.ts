// Built-in pages (crates/nunchiro-core/src/pages): a bot's plain text and keyed items in one of six templates. A page
// is a view, never an authority: every number on it is the core's and every button is an existing control.
import { useSyncExternalStore } from 'react';
import type { CoreClient } from '../api';

export type PageTemplate = 'brief' | 'loops' | 'spend' | 'list' | 'report' | 'fleet';
export type PageChanges = { new: number; changed: number; gone: number };
export type PageMeta = { id: string; title: string; template: PageTemplate; bot: string; place: string; updated: number; data_hash: string; changes: PageChanges };
export type PageItem = { key: string; title: string; text?: string; amount?: string; ref?: string; needs_you?: boolean };
export type PageData = { summary?: string; items: PageItem[] };
export type BriefCounts = { waiting_decisions: number; open_loops: number; overdue_loops: number; routines_due: number; routines_failed: number };
export type LoopRow = { id: string; kind: 'promise' | 'waiting'; who: string; what: string; due?: string; source: string; closed?: number };
export type PageLoops = { counts: { promises: number; waiting: number; overdue: number }; loops: LoopRow[]; today: string };
export type PageView = { meta: PageMeta; data: PageData; brief?: BriefCounts; loops?: PageLoops };

export const listPages = async (core: CoreClient) => ((await core.request({ op: 'page_list' })) as { pages: PageMeta[] }).pages;
export const getPage = async (core: CoreClient, id: string) => ((await core.request({ op: 'page_get', id })) as { page: PageView }).page;
/** Only on the owner's own send (PromptBar): the core puts the page's fenced reference above the words. */
export const askPage = (core: CoreClient, id: string, text: string) => core.request({ op: 'page_ask', id, text });

/** An item's link, by kind; anything else the core refused before it was stored. */
export type Ref = { kind: 'card' | 'item' | 'loop'; id: string } | { kind: 'link'; url: string };
export function refOf(raw: string | undefined): Ref | null {
  if (!raw) return null;
  if (raw.startsWith('https://')) return { kind: 'link', url: raw };
  const m = /^(card|item|loop):(.+)$/.exec(raw);
  return m ? { kind: m[1] as 'card' | 'item' | 'loop', id: m[2] } : null;
}

// One page tab at a time in the centre strip, as the project notes tab (projectnotes/projectNotes.ts).
export const PAGE_TAB = 'page:';
let shown: string | null = null;
const subs = new Set<() => void>();
const tabAsks = new Set<() => void>();
const ping = () => subs.forEach((f) => f());
const sub = (f: () => void) => (subs.add(f), () => void subs.delete(f));
export const usePageShown = () => useSyncExternalStore(sub, () => shown);
export const onShowPageTab = (f: () => void) => (tabAsks.add(f), () => void tabAsks.delete(f));
export const openPage = (id: string) => ((shown = id), ping(), tabAsks.forEach((f) => f()));
export const closePage = () => ((shown = null), ping());
