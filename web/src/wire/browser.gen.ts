// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/browser.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire browser_ts_is_current

export const BROWSER_OPS = [
  'browser',
  'browser_taken',
  'browser_next',
  'browser_done',
] as const;

export type BrowserOp = 'browser' | 'browser_taken' | 'browser_next' | 'browser_done';

export type BrowserVerb =
  | { readonly verb: 'open'; readonly url: string }
  | { readonly verb: 'goto'; readonly url: string }
  | { readonly verb: 'snapshot'; readonly tree?: boolean; readonly full?: boolean }
  | { readonly verb: 'screenshot'; readonly full?: boolean }
  | { readonly verb: 'click'; readonly index: number }
  | { readonly verb: 'fill'; readonly index: number; readonly text: string }
  | { readonly verb: 'select'; readonly index: number; readonly option: string }
  | { readonly verb: 'press'; readonly key: string }
  | { readonly verb: 'scroll'; readonly down: boolean }
  | { readonly verb: 'tabs' }
  | { readonly verb: 'tab'; readonly tab: number }
  | { readonly verb: 'handoff'; readonly reason: string }
  | { readonly verb: 'lease'; readonly host: string };

export type BrowserReq =
  | { readonly op: 'browser'; readonly verb: BrowserVerb; readonly note?: string | null }
  | { readonly op: 'browser_taken'; readonly space: string }
  | { readonly op: 'browser_next' }
  | {
      readonly op: 'browser_done';
      readonly id: number;
      readonly result: { readonly Ok: unknown } | { readonly Err: string };
    };
