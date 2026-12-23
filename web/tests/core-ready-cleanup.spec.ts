// A core that is not ready in time fails its test in the fixture's setup, before `use`: the fixture's own teardown never
// runs then. The fixture must stop that core all the same, or it lives on and the end of the run fails (global-setup.ts).
// No page is opened. Each test runs the fixture itself, so it needs no other test, on a retry or alone.
import { test, type TestInfo } from '@playwright/test';
import fs from 'node:fs';
import { Core, coreFixture, expect } from './fixtures';

for (const attach of ['works', 'fails'])
  test(`a core that is not ready in time is stopped and its error kept (the log's attachment ${attach})`, async ({}, info) => {
    const { ready, stop } = Core.prototype;
    const attached: string[] = [];
    let late: Core | undefined;
    let used = false;
    const its = {
      workerIndex: info.workerIndex,
      attach: async (name: string) => {
        if (attach === 'fails') throw new Error('attachment failed too');
        attached.push(name);
      },
    } as unknown as TestInfo;
    Core.prototype.ready = async function () {
      late = this;
      await expect.poll(() => false, { message: 'core not ready', timeout: 1000 }).toBe(true);
    };
    // A stop that fails as well must not hide why the test failed.
    Core.prototype.stop = async function () {
      await stop.call(this);
      throw new Error('stop failed too');
    };
    const running = () => !!late && late.proc.exitCode === null && late.proc.signalCode === null;
    try {
      const error = await coreFixture({}, async () => void (used = true), its).catch((e: Error) => e);
      expect.soft(String(error)).toContain('core not ready');
      expect.soft(used, 'the test body ran').toBe(false);
      expect.soft(running(), `core ${late?.proc.pid} still runs`).toBe(false);
      expect.soft(fs.existsSync(late!.home), late!.home).toBe(false);
      expect.soft(attached).toEqual(attach === 'works' ? ['core.log'] : []);
    } finally {
      Object.assign(Core.prototype, { ready, stop });
      if (running()) await late!.stop(); // only when the fixture did not
    }
  });
