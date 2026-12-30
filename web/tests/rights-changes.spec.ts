// The changes on the card for a file that holds rights: one line for each value, read from what the hook sends. No page.
import { expect, test } from '@playwright/test';
import { rightsChanges } from '../src/decisions/rights';
import type { Item } from '../src/tree/decisions';

const read = (old_string: string, new_string: string, outward: string | undefined = 'rights') =>
  rightsChanges({ outward, text: JSON.stringify({ file_path: '/home/x/settings.json', old_string, new_string }) } as Item);

test('rights_changes_pair_old_and_new: a changed, a new and a removed value, each once and by its names', () => {
  expect(read('/features/one: false\n/gone: 4', '/features/one: true\n/list/0: "x: y"')).toEqual([
    { name: 'features › one', from: 'false', to: 'true' },
    { name: 'gone', from: '4' },
    { name: 'list › 0', to: '"x: y"' },
  ]);
});

test('rights_changes_keep_a_key_clear: a slash or a tilde in a key is no step, and a coded letter stays a code', () => {
  expect(read('/places/~1a~1b ~0c: 1', '/places/~1a~1b ~0c: 2')).toEqual([{ name: 'places › /a/b ~c', from: '1', to: '2' }]);
  const key = 'a \\' + 'u203a b'; // the sign between the names, as the hook writes it in a key
  expect(read(`/${key}: 1`, `/${key}: 2`)?.[0].name).toBe(key);
});

test('rights_changes_only_in_their_own_form: any other request is shown as every edit', () => {
  expect(read('false', 'true')).toBeNull();
  expect(read('/a: 1\nrest', '/a: 2')).toBeNull();
  expect(read('', '')).toBeNull();
  expect(read('/a: 1', '/a: 2', 'mail')).toBeNull();
  expect(rightsChanges({ outward: 'rights', text: 'Do you want to make this edit?' } as Item)).toBeNull();
});
