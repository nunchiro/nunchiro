// SET-2 PR 2C: Request-only CoreClient wrapper for viewing/editing a remote machine's settings.
// Wraps CoreClient.forRequests (isolated accounts `listing` cache; throws ScopedClientError on direct socket ops),
// forwards via `machine_settings`, cancels stale replies via AbortSignal, tracks >400 ms reads for the Running pill,
// blocks writes when readOnly (version mismatch), and enters `uncertain` state after a post-send write transport error.
import { CoreClient, CoreRefusal, ScopeCancelledError, parseRefusalCode } from '../../api';
import { rawError } from '../../errors';

export type RemoteScopeStatus = 'ready' | 'running' | 'offline' | 'version_mismatch' | 'removed' | 'uncertain';

const SLOW_READ_MS = 400;

type Requests = Pick<CoreClient, 'request'>;
/** A settings request for another Mac, as this Mac's core passes it on. */
export const onMachine = (machine: string, inner: { op: string; [k: string]: unknown }) => ({ op: 'machine_settings', machine, inner });
/** Reads the settings of another Mac: no patch, so nothing changes there. */
export const readMachineSettings = (core: Requests, machine: string) => core.request(onMachine(machine, { op: 'quit_settings' }));
/** The linked Macs as this Mac's core knows them, or the one named. */
export const machineDetails = (core: Requests, alias?: string) => core.request({ op: 'machine_details', ...(alias ? { alias } : {}) });

/** Whether a settings request mutates state on the target machine (matches server `check_quit_patch`). */
export function isMutatingSettingsRequest(req: { op: string; [k: string]: unknown }): boolean {
  if (req.op === 'quit_settings') {
    const patch = req.patch as Record<string, unknown> | undefined;
    if (!patch || typeof patch !== 'object') return false;
    return Object.entries(patch).some(([k, v]) => {
      if (v === undefined || v === null || k === 'expected') return false; // `expected` alone only compares
      if (k === 'features' && typeof v === 'object') {
        return Object.keys(v as Record<string, unknown>).length > 0;
      }
      return true;
    });
  }
  if (req.op === 'agent_permission_set' || req.op === 'pr_live_set' || req.op === 'pr_front') return true;
  if (req.op === 'plugin') {
    const action = req.action as { do?: string; type?: string } | string | undefined;
    const kind = typeof action === 'string' ? action : (action?.do ?? action?.type);
    return kind === 'set' || kind === 'setting' || kind === 'install' || kind === 'remove' || kind === 'run';
  }
  return false;
}

/** True only when a write failed after send (transport drop / timeout), not on deterministic pre-send refusals. */
function isTransportFailure(err: unknown): boolean {
  if (!(err instanceof CoreRefusal)) return true;
  const msg = rawError(err);
  if (/not paired|being removed|not granted|local-only|unsupported_version:|unreachable/i.test(msg)) {
    return false;
  }
  return /timed out|timeout|broken pipe|connection reset|connection closed|connection dropped|disconnected|unexpected eof/i.test(msg);
}

export interface MachineCoreOptions {
  /** Dynamic read-only getter (or static boolean) so channel updates never rebuild/abort in-flight writes. */
  isReadOnly?: () => boolean;
  readOnly?: boolean;
  slowMs?: number;
  isUncertain?: () => boolean;
  onRunningChange?: (running: boolean) => void;
  onUncertain?: (message: string) => void;
  onOffline?: (message: string) => void;
}

export function createMachineCore(
  base: CoreClient,
  machine: string,
  signalOrGetter: AbortSignal | (() => AbortSignal),
  opts: MachineCoreOptions = {},
): CoreClient {
  const getSignal = typeof signalOrGetter === 'function' ? signalOrGetter : () => signalOrGetter;
  const slowMs = opts.slowMs ?? SLOW_READ_MS;
  let inFlightReads = 0;
  let slowTimer: ReturnType<typeof setTimeout> | null = null;
  let shownRunning = false;

  const stopTimer = () => {
    if (slowTimer !== null) {
      clearTimeout(slowTimer);
      slowTimer = null;
    }
  };
  const clearRunning = () => {
    stopTimer();
    if (shownRunning) {
      shownRunning = false;
      opts.onRunningChange?.(false);
    }
  };

  const attachAbort = (sig: AbortSignal) => {
    if (sig.aborted) clearRunning();
    else sig.addEventListener('abort', clearRunning, { once: true });
  };

  const startRead = (sig: AbortSignal) => {
    inFlightReads++;
    attachAbort(sig);
    if (inFlightReads === 1 && !shownRunning && !sig.aborted) {
      slowTimer = setTimeout(() => {
        slowTimer = null;
        if (!sig.aborted && inFlightReads > 0) {
          shownRunning = true;
          opts.onRunningChange?.(true);
        }
      }, slowMs);
    }
  };
  const endRead = () => {
    if (inFlightReads > 0) inFlightReads--;
    if (inFlightReads === 0) clearRunning();
  };

  return CoreClient.forRequests(async (req, reqSignal) => {
    const sig = reqSignal ?? getSignal();
    if (sig.aborted) throw new ScopeCancelledError();
    const mutating = isMutatingSettingsRequest(req);
    const readOnly = opts.isReadOnly ? opts.isReadOnly() : !!opts.readOnly;
    if (mutating && readOnly) {
      throw new CoreRefusal('unsupported_version: remote settings are read-only while versions do not match');
    }
    if (mutating && opts.isUncertain?.()) {
      throw new CoreRefusal('Could not confirm the previous change. Read again first.');
    }

    if (!mutating) startRead(sig);
    try {
      const reply = await base.request(onMachine(machine, req), sig);
      if (sig.aborted) throw new ScopeCancelledError();
      return reply;
    } catch (err) {
      if (sig.aborted) throw new ScopeCancelledError();
      const msg = err == null ? '' : rawError(err);
      if (mutating && isTransportFailure(err)) {
        opts.onUncertain?.(msg);
      } else if (!mutating && parseRefusalCode(msg) === 'offline') {
        opts.onOffline?.(msg);
      }
      throw err;
    } finally {
      if (!mutating) endRead();
    }
  }, machine);
}
