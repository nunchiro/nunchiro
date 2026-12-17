import type { CoreClient } from '../api';
import type { HandsOp } from '../wire/hands.gen';

export function sendHands(core: CoreClient, op: HandsOp, payload?: Record<string, unknown>) {
  return core.request(payload ? { op, ...payload } : { op });
}
