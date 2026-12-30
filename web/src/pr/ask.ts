import { hasRefusalCode } from '../api';
import { rawError } from '../errors';

/** Asks for what a tab of the PR window shows. While the core is busy it is asked again after a pause, and `bad` has shown
 *  why with a Try again by then. Returns the end of it: a closed tab asks nothing more. */
export function ask<R>(send: () => Promise<R>, good: (r: R) => void, bad: (error: string) => void) {
  let live = true;
  let again: ReturnType<typeof setTimeout> | undefined;
  const go = () =>
    void send().then(
      (r) => live && good(r),
      (e: unknown) => {
        if (!live) return;
        bad(rawError(e));
        if (hasRefusalCode(e, 'too_many_requests')) again = setTimeout(go, 1000);
      },
    );
  go();
  return () => ((live = false), clearTimeout(again));
}
