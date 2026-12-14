// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/page.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire page_ts_is_current

export const PAGE_OPS = [
  'page_list',
  'page_get',
  'page_put',
  'page_ask',
] as const;

export type PageOp = 'page_list' | 'page_get' | 'page_put' | 'page_ask';

export type WirePageTemplate = 'brief' | 'loops' | 'spend' | 'list' | 'report' | 'fleet';

export type WirePageChanges = {
  readonly new: number;
  readonly changed: number;
  readonly gone: number;
};

export type WirePageMeta = {
  readonly id: string;
  readonly title: string;
  readonly template: WirePageTemplate;
  readonly bot: string;
  readonly place: string;
  readonly updated: number;
  readonly data_hash: string;
  readonly changes: WirePageChanges;
};

export type WirePageItem = {
  readonly key: string;
  readonly title: string;
  readonly text?: string;
  readonly amount?: string;
  readonly ref?: string;
  readonly needs_you?: boolean;
};

export type WirePageData = {
  readonly summary?: string;
  readonly items: readonly WirePageItem[];
};

export type PageReq =
  | { readonly op: 'page_list' }
  | { readonly op: 'page_get'; readonly id: string }
  | {
      readonly op: 'page_put';
      readonly id: string;
      readonly template: WirePageTemplate;
      readonly title: string;
      readonly data: unknown;
    }
  | { readonly op: 'page_ask'; readonly id: string; readonly text: string };
