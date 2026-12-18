// Declarative bot template types mirroring crates/nunchiro-core/src/templates.rs and caps/reach.rs.
export type TemplateGroup = 'meta' | 'coding' | 'daily' | 'research' | 'specialist';
export type SeatHint = 'none' | 'chief' | 'lead';
export type InstallPartKind = 'bot' | 'routine' | 'trigger' | 'skill' | 'need';

export interface InstallPart {
  id: string;
  kind: InstallPartKind;
  label: string;
  detail: string;
  precheck?: string;
  default_on: boolean;
  checked: boolean;
}

export interface RoutinePreview {
  label: string;
  when: string;
  task: string;
  precheck?: string;
}

export interface TriggerPreview {
  name: string;
  on: 'cli' | 'github';
  repo?: string;
  event?: string;
  label?: string;
  task: string;
}

export interface SkillPreview {
  name: string;
  content: string;
}

export interface GrantsSpec {
  readonly mcp?: readonly string[];
  readonly home_connectors?: boolean;
  readonly native_mcp?: 'inherit' | 'off';
}

export interface InstallDetails {
  seat: SeatHint;
  soul?: string;
  routines?: RoutinePreview[];
  triggers?: TriggerPreview[];
  skills?: SkillPreview[];
  grants?: GrantsSpec;
}

export interface ReachSpec {
  private: boolean;
  web: 'none' | 'sealed' | 'named';
  hands: boolean;
}

export type WebReach = 'None' | 'Sealed' | { Named: number[] };

export interface ReachState {
  private: boolean;
  web: WebReach;
  hands: boolean;
}

export interface TemplateInfo {
  key: string;
  group: TemplateGroup;
  name: string;
  job: string;
  description: string;
  seat: SeatHint;
  reach: ReachSpec;
  hash: string;
  parts: InstallPart[];
  details?: InstallDetails;
}

export type InstallAsk = {
  type: 'install';
  key: string;
  name: string;
  job: string;
  group: TemplateGroup;
  place: string;
  hash: string;
  source_dir?: string;
  parts: InstallPart[];
  reach: ReachState;
  staged_by_owner: boolean;
  staged_by_label?: string;
  details?: InstallDetails;
  imported?: boolean;
  dropped?: string[];
};
