// T-9 (settings-field-set.spec.ts): exposes the live FIELDS registry (built-in + registered) to Playwright without touching production code.
import { FIELDS } from '../../src/features/registry';

if ((window as { __NUNCHIRO_FIELDS_PROBE__?: boolean }).__NUNCHIRO_FIELDS_PROBE__) {
  (window as { __NUNCHIRO_FIELDS__?: () => typeof FIELDS }).__NUNCHIRO_FIELDS__ = () => FIELDS.map((f) => ({ ...f }));
}
