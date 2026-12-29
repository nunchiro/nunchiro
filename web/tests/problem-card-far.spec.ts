// The problem card of a session on another Mac: its "Sign in" would add an account on this Mac (every sign-in request is
// local to its core), so the card says where to sign in and has no button.
import type { Session } from '../src/types';
import { expect, openChat, test } from './fixtures/chat/harness';
import { seed } from './inspector-seed';

const signedOut = (more: Partial<Session>) => ({ problem: { case: 'logged_out', cause: 'Claude is signed out.' }, ...more }) as Partial<Session>;
const SIGN_INS = ['account_add', 'account_sign_in', 'acp_agent_login', 'acp_agent_sign_in'];

for (const [what, more] of [
  ['claude', {}],
  ['an ACP agent', { kind: 'acp', acp_agent: 'gemini' }],
] as [string, Partial<Session>][])
  test(`sign_in_on_another_mac_is_said_in_words (${what})`, async ({ page, chatCore }) => {
    const s = chatCore.chat('far');
    const core = await seed(page, { machines: ['mini', 'studio'], patch: signedOut({ ...more, machine: 'studio' }) });
    await openChat(page, s.id);
    const band = page.locator('.problem-band');
    await expect(band).toHaveAttribute('data-problem', 'logged_out');
    await expect(band).toContainText('Sign in on studio, in its Nunchiro window.');
    await expect(band.getByRole('button', { name: 'Sign in' })).toHaveCount(0);
    expect(core.sent.filter((r) => SIGN_INS.includes(r.op))).toEqual([]);
  });

test('sign_in_on_this_mac_keeps_its_button', async ({ page, chatCore }) => {
  const s = chatCore.chat('near');
  await seed(page, { machines: ['mini', 'studio'], patch: signedOut({}) });
  await openChat(page, s.id);
  const band = page.locator('.problem-band');
  await expect(band.getByRole('button', { name: 'Sign in' })).toBeVisible();
  await expect(band).not.toContainText('Sign in on');
});
