// Mixed-client compatibility fixtures for typed WebSocket refusals, structured `refusal: { code, params }`
// sibling parsing, old-core fallback, CoreClient `ws.onmessage`, Rust<->TS parity, and forward-compatible
// unknown-variant handling (ADR 0004).
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import {
  CoreClient,
  CoreRefusal,
  busyRetry,
  hasRefusalCode,
  parseRefusalCode,
  parseWireRefusalCode,
  parseWsRefusalSibling,
  parseWsResponse,
} from '../src/api';
import { askOf, setAsks } from '../src/ask/asks';
import { UnknownOwnerCard } from '../src/decisions/UnknownOwnerCard';
import { explainError, isHeld, isLowMemory } from '../src/errors';
import { makeT } from '../src/i18n';
import { plan } from '../src/queue/answer';
import { hasCard, isUnknownOwnerAsk, rowPlan } from '../src/tree/decisions';
import { safeKindKey } from '../src/types';
import { CORE_REFUSAL_CODES, HANDS_REFUSAL_CODES, REMOTE_REFUSAL_CODES } from '../src/wire/refusal';

test('new_core_ws_refusal_sibling_takes_priority_and_preserves_params', async () => {
  const t = makeT('en', 'en');
  const frame = {
    id: 1,
    response: { Err: 'offline: studio unreachable' },
    refusal: { code: 'offline', params: { machine: 'studio' } },
  };
  const parsed = parseWsResponse(frame);
  expect(parsed).toEqual({
    kind: 'err',
    raw: 'offline: studio unreachable',
    code: 'offline',
    params: { machine: 'studio' },
    hasExplicitRefusal: true,
  });

  // New-core sibling code drives CoreRefusal.wireCode and params even when message text is customized.
  const busyFrame = parseWsResponse({
    id: 2,
    response: { Err: 'rate limited by daemon' },
    refusal: { code: 'too_many_requests', params: { retry_after_ms: 300 } },
  });
  expect(busyFrame.kind).toBe('err');
  if (busyFrame.kind !== 'err') return;
  const err = new CoreRefusal(busyFrame.raw, {
    code: busyFrame.code,
    params: busyFrame.params,
    hasExplicitRefusal: busyFrame.hasExplicitRefusal,
  });
  expect(err.wireCode).toBe('too_many_requests');
  expect(err.knownCode).toBe('too_many_requests');
  expect(err.params).toEqual({ retry_after_ms: 300 });
  expect(explainError(t as never, err)).toMatchObject({
    known: true,
    what: t('settings.err.busy'),
  });

  // busyRetry retries `too_many_requests` cleanly via structured code.
  let tries = 0;
  const result = await busyRetry(async () => {
    tries += 1;
    if (tries < 2) throw err;
    return 'ok';
  });
  expect(result).toBe('ok');
  expect(tries).toBe(2);
});

test('old_core_without_refusal_sibling_falls_back_to_prefix_and_legacy_wording', () => {
  const t = makeT('en', 'en');
  const cases: [string, string][] = [
    ['offline: host down', 'offline'],
    ['hands_app_denied: app is denied', 'hands_app_denied'],
    ['hands_handoff: user took over', 'hands_handoff'],
    ['hands_handoff: may_have_run: kill-switch stopped Nunchiro Hands', 'may_have_run'],
    ['hands_vault_locked: keychain_locked: the login keychain is locked', 'hands_vault_locked'],
    ['uncertain: the send may have gone in; it is not retyped', 'uncertain'],
    ['agent_ended: the agent has ended; type in the terminal', 'agent_ended'],
    ['no_interrupt: this agent cannot take a message while it works; it stays queued', 'no_interrupt'],
    ['too many requests in flight; try again', 'too_many_requests'],
    ['malformed request', 'malformed_request'],
    ['session not found', 'session_not_found'],
    ['core is stopping; request not served', 'core_stopping'],
    ['no teammate alice', 'no_teammate'],
    ['search canceled', 'search_canceled'],
    ['unknown task operation', 'unsupported_operation'],
    ['choose a registered project', 'project_not_registered'],
  ];
  for (const [wire, expectedCode] of cases) {
    const parsed = parseWsResponse({ id: 10, response: { Err: wire } });
    expect(parsed, wire).toEqual({
      kind: 'err',
      raw: wire,
      code: expectedCode,
      params: {},
      hasExplicitRefusal: false,
    });
    expect(parseWireRefusalCode(wire), wire).toBe(expectedCode);
    const err = new CoreRefusal(wire);
    expect(err.wireCode, wire).toBe(expectedCode);
    expect(hasRefusalCode(err, expectedCode as never), wire).toBe(true);
  }
  // Prototype keys must never match legacy exact lookups or safeKindKey.
  expect(parseWireRefusalCode('toString')).toBeNull();
  expect(parseWireRefusalCode('constructor')).toBeNull();
  expect(parseWireRefusalCode('__proto__')).toBeNull();
  expect(safeKindKey('toString')).toBe('walk8.kind.owner');
  expect(safeKindKey('constructor')).toBe('walk8.kind.owner');

  expect(parseRefusalCode('offline: host down')).toBe('offline');
  expect(parseRefusalCode('plain prose')).toBeNull();

  const handsErr = new CoreRefusal('hands_app_denied: blocked');
  expect(explainError(t as never, handsErr)).toMatchObject({
    known: true,
    what: t('step.err.handsAppDenied'),
  });
  expect(explainError(t as never, new CoreRefusal('no_teammate: no teammate bob'))).toMatchObject({
    known: true,
    what: t('err.g.extGone'),
  });
  expect(explainError(t as never, new CoreRefusal('search_canceled: search canceled'))).toMatchObject({
    known: true,
    what: t('err.h.later'),
  });
});

test('unknown_future_refusal_code_and_spoofing_fail_closed', async () => {
  const t = makeT('en', 'en');
  // Adversarial: explicit unknown future code MUST NEVER scrape `offline:` from `response.Err`.
  const spoofedFuture = parseWsResponse({
    id: 20,
    response: { Err: 'offline: too many requests in flight on Mars' },
    refusal: { code: 'future_refusal_v99', params: { planet: 'mars' } },
  });
  expect(spoofedFuture).toEqual({
    kind: 'err',
    raw: 'offline: too many requests in flight on Mars',
    code: 'future_refusal_v99',
    params: { planet: 'mars' },
    hasExplicitRefusal: true,
  });
  if (spoofedFuture.kind !== 'err') return;
  const err = new CoreRefusal(spoofedFuture.raw, {
    code: spoofedFuture.code,
    params: spoofedFuture.params,
    hasExplicitRefusal: spoofedFuture.hasExplicitRefusal,
  });
  expect(err.wireCode).toBe('future_refusal_v99');
  expect(err.knownCode).toBeNull();
  expect(err.code).toBeNull();
  expect(hasRefusalCode(err, 'offline')).toBe(false);
  expect(isHeld(err)).toBe(false);
  expect(isLowMemory(err)).toBe(false);

  // Unknown future code must NEVER be retried or prose-scraped into a known busy/approval/held line.
  const explained = explainError(t as never, err);
  expect(explained.known).toBe(false);
  expect(explained.details).toBe('offline: too many requests in flight on Mars');

  const spoofedHeld = new CoreRefusal('Your Mac is low on memory, so the new session was not started', {
    code: 'future_hold_v99',
    hasExplicitRefusal: true,
  });
  expect(isHeld(spoofedHeld)).toBe(false);
  expect(isLowMemory(spoofedHeld)).toBe(false);

  // Adversarial: malformed explicit `refusal` sibling MUST fail closed (code: null) and NEVER scrape `response.Err`.
  for (const badSibling of [{ code: 123 }, { code: { v: 2 } }, null]) {
    const parsed = parseWsResponse({
      id: 23,
      response: { Err: 'offline: spoofed remote failure' },
      refusal: badSibling,
    });
    expect(parsed).toEqual({
      kind: 'err',
      raw: 'offline: spoofed remote failure',
      code: null,
      params: {},
      hasExplicitRefusal: true,
    });
    if (parsed.kind !== 'err') return;
    const badErr = new CoreRefusal(parsed.raw, {
      code: parsed.code,
      params: parsed.params,
      hasExplicitRefusal: parsed.hasExplicitRefusal,
    });
    expect(badErr.code).toBeNull();
    expect(badErr.wireCode).toBeNull();
    expect(badErr.knownCode).toBeNull();
    expect(hasRefusalCode(badErr, 'offline')).toBe(false);
    expect(explainError(t as never, badErr).known).toBe(false);
  }

  let attempts = 0;
  await expect(
    busyRetry(async () => {
      attempts += 1;
      throw err;
    }),
  ).rejects.toBe(err);
  expect(attempts).toBe(1);

  // Malformed WS response envelopes degrade to `invalid` without throwing.
  expect(parseWsResponse({ id: 21, response: { FutureVariant: {} } })).toEqual({ kind: 'invalid' });
  expect(parseWsResponse({ id: 22, response: null })).toEqual({ kind: 'invalid' });
  expect(parseWsRefusalSibling({ code: 123 })).toBeNull();
  expect(parseWsRefusalSibling({ code: { kind: 'future_obj_code' }, params: { a: 1 } })).toEqual({
    code: 'future_obj_code',
    params: { a: 1 },
  });
});

test('core_client_ws_onmessage_end_to_end_refusals_frames_and_snapshots', async () => {
  const t = makeT('en', 'en');
  class FakeWebSocket {
    static readonly OPEN = 1;
    static last: FakeWebSocket | null = null;
    readonly OPEN = 1;
    readyState = 1;
    binaryType = 'arraybuffer';
    sent: string[] = [];
    onopen: ((ev: Event) => void) | null = null;
    onmessage: ((ev: MessageEvent) => void) | null = null;
    onclose: (() => void) | null = null;
    constructor(_url: string, _protocols?: string[]) {
      FakeWebSocket.last = this;
    }
    send(data: string) {
      this.sent.push(data);
    }
    close() {
      this.readyState = 3;
    }
    deliver(data: string) {
      this.onmessage?.({ data } as MessageEvent);
    }
  }

  const g = globalThis as unknown as { WebSocket?: unknown; window?: unknown };
  const prevWs = g.WebSocket;
  const prevWin = g.window;
  g.WebSocket = FakeWebSocket;
  if (!g.window) g.window = {};

  const client = new CoreClient({ port: 19999, token: 'test-token' });
  const snapshots: Array<{ s: unknown[] }> = [];
  client.onSnapshot = (s) => snapshots.push({ s });
  try {
    client.connect();
    const ws = FakeWebSocket.last!;
    expect(ws).toBeTruthy();
    ws.onopen?.(new Event('open'));

    const nextId = () => JSON.parse(ws.sent[ws.sent.length - 1]).id as number;

    // 1. Malformed JSON and unknown future `event` frames are ignored without throwing or wedging.
    ws.deliver('{not-valid-json');
    ws.deliver('[]');
    ws.deliver(JSON.stringify({ event: 'future_event_v99', payload: { x: 1 } }));

    // 2. Snapshot with sessions+asks updates both; snapshot missing `sessions` is skipped;
    //    subsequent valid snapshot omitting `asks` (core skip_serializing_if empty) clears the ask store.
    ws.deliver(
      JSON.stringify({
        event: 'snapshot',
        sessions: [{ id: 's-1', label: 'A', state: 'running', pending: [] }],
        asks: [{ v: 1, id: 'ask-stale-1', shape: 'reply', tier: 'tap', title: 'Q', bound: 'b', actions: [{ type: 'words' }], who: { session: 's-1' }, kind: 'item_ask' }],
      }),
    );
    expect(snapshots).toHaveLength(1);
    expect(snapshots[0].s).toHaveLength(1);
    expect(askOf('ask-stale-1')?.id).toBe('ask-stale-1');
    ws.deliver(JSON.stringify({ event: 'snapshot', asks: [] }));
    expect(snapshots).toHaveLength(1);
    expect(askOf('ask-stale-1')?.id).toBe('ask-stale-1');
    ws.deliver(JSON.stringify({ event: 'snapshot', sessions: [] }));
    expect(snapshots).toHaveLength(2);
    expect(snapshots[1].s).toEqual([]);
    expect(askOf('ask-stale-1')).toBeUndefined();

    // 3. Normal Ok reply resolves pending request.
    const okReq = client.request({ op: 'list' });
    ws.deliver(JSON.stringify({ id: nextId(), response: { Ok: { type: 'ack' } } }));
    await expect(okReq).resolves.toEqual({ type: 'ack' });

    // 4. Bare legacy `malformed request` maps to `core.tooOld`; detailed `malformed_request: <detail>` keeps detail.
    const bareMalformed = client.request({ op: 'list' });
    ws.deliver(JSON.stringify({ id: nextId(), response: { Err: 'malformed request' }, refusal: { code: 'malformed_request', params: {} } }));
    await bareMalformed.then(
      () => {
        throw new Error('expected rejection');
      },
      (e: unknown) => {
        expect(e).toBeInstanceOf(CoreRefusal);
        expect((e as CoreRefusal).message).toBe(t('core.tooOld'));
        expect((e as CoreRefusal).wireCode).toBe('malformed_request');
      },
    );

    const detailMalformed = client.request({ op: 'list' });
    ws.deliver(
      JSON.stringify({
        id: nextId(),
        response: { Err: 'malformed_request: missing field target' },
        refusal: { code: 'malformed_request', params: {} },
      }),
    );
    await detailMalformed.then(
      () => {
        throw new Error('expected rejection');
      },
      (e: unknown) => {
        expect(e).toBeInstanceOf(CoreRefusal);
        expect((e as CoreRefusal).message).toBe('malformed_request: missing field target');
        expect((e as CoreRefusal).message).not.toBe(t('core.tooOld'));
      },
    );

    // 5. Explicit unknown sibling cannot be spoofed by `offline:` inside `response.Err`.
    const spoofReq = client.request({ op: 'list' });
    ws.deliver(
      JSON.stringify({
        id: nextId(),
        response: { Err: 'offline: spoofed' },
        refusal: { code: 'future_v99', params: {} },
      }),
    );
    await spoofReq.then(
      () => {
        throw new Error('expected rejection');
      },
      (e: unknown) => {
        expect(e).toBeInstanceOf(CoreRefusal);
        const ref = e as CoreRefusal;
        expect(ref.wireCode).toBe('future_v99');
        expect(ref.code).toBeNull();
        expect(hasRefusalCode(ref, 'offline')).toBe(false);
      },
    );

    // 6. Unreadable/invalid WS response envelope rejects with plain Error (NOT CoreRefusal), so composer treats it as uncertain.
    const invalidEnv = client.request({ op: 'list' });
    ws.deliver(JSON.stringify({ id: nextId(), response: { FutureReplyVariant: {} } }));
    await invalidEnv.then(
      () => {
        throw new Error('expected rejection');
      },
      (e: unknown) => {
        expect(e).toBeInstanceOf(Error);
        expect(e).not.toBeInstanceOf(CoreRefusal);
        expect((e as Error).message).toBe('unexpected response');
      },
    );
  } finally {
    setAsks([]);
    client.close();
    g.WebSocket = prevWs;
    g.window = prevWin;
  }
});

test('unknown_decision_kind_unknown_owner_ask_and_unknown_owner_card_fail_closed', () => {
  const t = makeT('en', 'en');

  // Unknown future Decision.kind fails closed: no mutating choices or approvals, honest version note, safe label key.
  const futureDecision = {
    id: 'dec-future-1',
    kind: 'future_decision_v99',
    session_id: 's-1',
    text: 'Future prompt from newer core',
    choices: [{ label: '1. Allow everything', changes_settings: false }],
    sources: [],
    actionable: true,
    observed_at: 0,
  } as never;
  const futurePlan = plan(futureDecision, undefined, t);
  expect(futurePlan.acts).toEqual([]);
  expect(futurePlan.terminal).toEqual([]);
  expect(futurePlan.note).toBe(t('settings.err.version'));
  expect(safeKindKey('future_decision_v99')).toBe('walk8.kind.owner');

  // Unknown future OwnerAsk.type keeps identity, never offers approve/allow, and UnknownOwnerCard has zero buttons.
  const futureOwner = {
    id: 'own-future-1',
    kind: 'owner',
    session_id: 's-1',
    text: 'Future\u0007\u202e owner approval from newer core',
    choices: [],
    sources: [],
    actionable: true,
    observed_at: 0,
    owner: { type: 'future_owner_ask_v99', extra: 42 },
  } as never;
  expect(isUnknownOwnerAsk(futureOwner)).toBe(true);
  expect(hasCard(futureOwner)).toBe(true);
  expect(plan(futureOwner, undefined, t)).toEqual({ acts: [], terminal: [], note: t('settings.err.version') });
  expect(rowPlan([futureOwner], undefined, t).allow).toBeUndefined();
  expect(rowPlan([futureOwner], undefined, t).deny).toBeUndefined();

  // Retired phantom `budget` owner ask must route to UnknownOwnerCard and remain read-only in plan().
  const retiredBudget = {
    id: 'own-budget-1',
    kind: 'owner',
    session_id: 's-1',
    text: 'Legacy budget ask',
    choices: [],
    sources: [],
    actionable: true,
    observed_at: 0,
    owner: { type: 'budget' },
  } as never;
  expect(isUnknownOwnerAsk(retiredBudget)).toBe(true);
  expect(hasCard(retiredBudget)).toBe(true);
  expect(plan(retiredBudget, undefined, t)).toEqual({ acts: [], terminal: [], note: t('settings.err.version') });

  // Render UnknownOwnerCard: read-only notice, sanitized text in aria-label and body, zero buttons.
  const html = renderToStaticMarkup(createElement(UnknownOwnerCard, { d: futureOwner, t }));
  expect(html).toContain('data-unknown-owner-kind="future_owner_ask_v99"');
  expect(html).not.toContain('<button');
  expect(html).not.toContain('\u0007');
  expect(html).toContain('aria-label="Future owner approval from newer core"');
  expect(html).toContain('<p class="dc-what">Future owner approval from newer core</p>');
  expect(html).toContain(t('settings.err.version'));
});

test('rust_and_ts_refusal_code_lists_stay_in_exact_parity', () => {
  const refusalRs = fs.readFileSync(new URL('../../crates/nunchiro-wire/src/refusal.rs', import.meta.url), 'utf8');
  const handsRs = fs.readFileSync(new URL('../../crates/nunchiro-wire/src/hands/refusal.rs', import.meta.url), 'utf8');

  const extractQuoted = (block: string) => [...block.matchAll(/"([a-z0-9_]+)"/g)].map((m) => m[1]);

  const remoteMatch = refusalRs.match(/impl RefusalCode \{[\s\S]*?pub const fn as_str[\s\S]*?match self \{([\s\S]*?)\n\s*\}\n\s*\}/);
  expect(remoteMatch, 'RefusalCode::as_str not found').toBeTruthy();
  expect([...REMOTE_REFUSAL_CODES].sort()).toEqual(extractQuoted(remoteMatch![1]).sort());

  const coreMatch = refusalRs.match(/impl CoreRefusalCode \{[\s\S]*?pub const fn as_str[\s\S]*?match self \{([\s\S]*?)\n\s*\}\n\s*\}/);
  expect(coreMatch, 'CoreRefusalCode::as_str not found').toBeTruthy();
  expect([...CORE_REFUSAL_CODES].sort()).toEqual(extractQuoted(coreMatch![1]).sort());

  const handsMatch = handsRs.match(/pub const KNOWN_CODES: &\[&str\] = &\[([\s\S]*?)\];/);
  expect(handsMatch, 'HandsRefusalCode::KNOWN_CODES not found').toBeTruthy();
  expect([...HANDS_REFUSAL_CODES].sort()).toEqual(extractQuoted(handsMatch![1]).sort());
});
