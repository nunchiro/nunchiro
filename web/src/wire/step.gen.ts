// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/step.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire step_ts_is_current

export const STEP_OPS = [
  'step_shot',
] as const;

export type StepOp = 'step_shot';

export type StepField = {
  readonly label: string;
  readonly value: string;
};

export type HandoffReason = 'pay';

export type StepReq = { readonly op: 'step_shot'; readonly sha: string };
