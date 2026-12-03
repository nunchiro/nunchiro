// Which refused requests a window never got an answer for. The core runs a few jobs at once and refuses the next one;
// the window asks the same request again (api.ts busyRetry).

/** One answered request: `request` as it was sent; `sent` and `got` place its two frames in the order of all frames. */
export type Answered = { request: { op: string }; sent: number; got: number; ok: boolean; err?: string };

/** The whole request with its keys in one order: two requests are the same read only when every parameter matches. */
const whole = (request: Answered['request']) =>
  JSON.stringify(request, (_k, v) => (v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([x], [y]) => (x < y ? -1 : 1))) : v));

/** The refusals not answered by the same request, asked again after the refusal came back. */
export const unrecovered = <A extends Answered>(answers: A[]) =>
  answers.filter((a) => /too many requests/.test(a.err ?? '') && !answers.some((b) => b.ok && b.sent > a.got && whole(b.request) === whole(a.request)));
