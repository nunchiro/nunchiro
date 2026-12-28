// The machine requests the Machines page, the link dialog and the Projects page send, in one typed place. The op
// name is a typed argument, so a new call site picks from these unions instead of hand-typing another `op` literal
// (ARCHITECTURE.md, arch ratchet R5).
import type { CoreClient } from '../api';

export type MachineOp = 'machine_status' | 'links' | 'machine_policy' | 'remote' | 'task' | 'project_folders';
/** `machine_policy` actions. */
export type PolicyOp = 'set' | 'when' | 'link' | 'unlink' | 'folder_set';
/** Requests a linked machine answers through `remote`. */
export type RemoteOp = 'health' | 'folder_probe' | 'account_usage' | 'usage_detail';
/** `when` rule actions. */
export type RuleOp = 'remove' | 'reset';

type Body = Record<string, unknown>;

export const machineCall = (core: CoreClient, op: MachineOp, body: Body = {}) => core.request({ op, ...body });

const folderReads = new WeakMap<CoreClient, Promise<unknown>>();
/** The core looks at every project's folder, and a stalled disk never answers: the tree and Settings share one read at a time. */
export function projectFolders(core: CoreClient) {
  const now = folderReads.get(core) ?? machineCall(core, 'project_folders').finally(() => folderReads.delete(core));
  folderReads.set(core, now);
  return now;
}

export const policyCall = (core: CoreClient, op: PolicyOp, body: Body = {}) => machineCall(core, 'machine_policy', { action: { op, ...body } });

export const remoteCall = (core: CoreClient, machine: string, op: RemoteOp, body: Body = {}, user?: string) =>
  machineCall(core, 'remote', { machine, ...(user ? { user } : {}), request: { op, ...body } });

export const ruleAction = (op: RuleOp, index?: number) => ({ op, ...(index == null ? {} : { index }) });
