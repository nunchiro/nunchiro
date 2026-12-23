// A core that is not ready in time fails its test in the fixture's setup, before `use`: the fixture's own teardown never
// runs then. The fixture must stop that core all the same, or it lives on and the end of the run fails (global-setup.ts).
// No page is opened. The first test fails on purpose (`test.fail`); the second reads what it left.
import type { TestInfo } from '@playwright/test';
import fs from 'node:fs';
import { Core, expect, test } from './fixtures';

const { ready, stop } = Core.prototype;
let late: Core | undefined;
let failed: TestInfo | undefined;

test.beforeAll(() => {
  Core.prototype.ready = async function () {
    late = this;
    await expect.poll(() => false, { message: 'core not ready', timeout: 1000 }).toBe(true);
  };
  // A stop that fails as well must not hide why the test failed.
  Core.prototype.stop = async function () {
    await stop.call(this);
    throw new Error('stop failed too');
  };
});
test.afterAll(() => {
  Object.assign(Core.prototype, { ready, stop });
});

test.beforeEach(({}, info) => {
  failed ??= info;
});

test.fail('a core that is not ready in time fails its test', async ({ core }) => {
  expect(core).toBeUndefined(); // never reached
});

test('a core that was not ready in time leaves no process and no home', () => {
  // First: a test that failed for another reason (or this one run alone) proves nothing.
  expect(failed?.errors.map((e) => e.message)).toEqual([expect.stringContaining('core not ready')]);
  const { proc, home } = late!;
  expect(proc.exitCode !== null || proc.signalCode !== null, `core ${proc.pid} still runs`).toBe(true);
  expect(fs.existsSync(home), home).toBe(false);
  expect(failed?.attachments.map((a) => a.name)).toContain('core.log');
});
