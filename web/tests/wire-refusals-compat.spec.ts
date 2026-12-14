// Mixed-client compatibility fixtures for typed WebSocket refusals, structured `refusal: { code, params }`
// sibling parsing, old-core fallback, and forward-compatible unknown-variant handling (ADR 0004).
import { expect, test } from '@playwright/test';
import {
  CoreRefusal,
  busyRetry,
  hasRefusalCode,
  parseRefusalCode,
  parseWireRefusalCode,
  parseWsRefusalSibling,
  parseWsResponse,
} from '../src/api';
import { explainError, isHeld } from '../src/errors';
import { makeT } from '../src/i18n';
import { plan } from '../src/queue/answer';
import { hasCard, isUnknownOwnerAsk, rowPlan } from '../src/tree/decisions';
import { safeKindKey } from '../src/types';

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
    raw: busyFrame.raw,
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
    ['uncertain: the send may have gone in; it is not retyped', 'uncertain'],
    ['agent_ended: the agent has ended; type in the terminal', 'agent_ended'],
    ['no_interrupt: this agent cannot take a message while it works; it stays queued', 'no_interrupt'],
    ['too many requests in flight; try again', 'too_many_requests'],
    ['malformed request', 'malformed_request'],
    ['session not found', 'session_not_found'],
    ['core is stopping; request not served', 'core_stopping'],
  ];
  for (const [wire, expectedCode] of cases) {
    const parsed = parseWsResponse({ id: 10, response: { Err: wire } });
    expect(parsed, wire).toEqual({ kind: 'err', raw: wire, code: expectedCode, params: {} });
    expect(parseWireRefusalCode(wire), wire).toBe(expectedCode);
    const err = new CoreRefusal(wire);
    expect(err.wireCode, wire).toBe(expectedCode);
    expect(hasRefusalCode(err, expectedCode as never), wire).toBe(true);
  }
  expect(parseRefusalCode('offline: host down')).toBe('offline');
  expect(parseRefusalCode('plain prose')).toBeNull();
  const handsErr = new CoreRefusal('hands_app_denied: blocked');
  expect(explainError(t as never, handsErr)).toMatchObject({
    known: true,
    what: t('step.err.handsAppDenied'),
  });
});

test('unknown_future_refusal_code_displays_cleanly_without_implying_retry_or_approval', async () => {
  const t = makeT('en', 'en');
  const parsed = parseWsResponse({
    id: 20,
    response: { Err: 'future_refusal_v99: too many requests in flight on Mars' },
    refusal: { code: 'future_refusal_v99', params: { planet: 'mars' } },
  });
  expect(parsed).toEqual({
    kind: 'err',
    raw: 'future_refusal_v99: too many requests in flight on Mars',
    code: 'future_refusal_v99',
    params: { planet: 'mars' },
  });
  if (parsed.kind !== 'err') return;
  const err = new CoreRefusal(parsed.raw, {
    code: parsed.code,
    params: parsed.params,
    raw: parsed.raw,
  });
  expect(err.wireCode).toBe('future_refusal_v99');
  expect(err.knownCode).toBeNull();
  expect(err.code).toBeNull();
  expect(isHeld(err)).toBe(false);

  // Unknown future code must NEVER be retried or prose-scraped into a known busy/approval line.
  const explained = explainError(t as never, err);
  expect(explained.known).toBe(false);
  expect(explained.details).toBe('future_refusal_v99: too many requests in flight on Mars');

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

test('unknown_decision_kind_and_unknown_owner_ask_fail_closed_with_identity_preserved', () => {
  const t = makeT('en', 'en');

  // Unknown future Decision.kind fails closed: no mutating choices or approvals, safe label key.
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
  expect(safeKindKey('future_decision_v99')).toBe('walk8.kind.owner');

  // Unknown future OwnerAsk.type keeps identity for Decisions rendering and disables approve/allow.
  const futureOwner = {
    id: 'own-future-1',
    kind: 'owner',
    session_id: 's-1',
    text: 'Future owner approval from newer core',
    choices: [],
    sources: [],
    actionable: true,
    observed_at: 0,
    owner: { type: 'future_owner_ask_v99', extra: 42 },
  } as never;
  expect(isUnknownOwnerAsk(futureOwner)).toBe(true);
  expect(hasCard(futureOwner)).toBe(true);
  const ownerPlan = plan(futureOwner, undefined, t);
  expect(ownerPlan.acts.map((a) => a.answer.type)).toEqual(['deny']);
  expect(rowPlan([futureOwner], undefined, t).allow).toBeUndefined();
});
