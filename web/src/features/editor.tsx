// Ticket 375: the editor Open in editor uses (a project row, a worktree or session row, a terminal path). A core value,
// `features` key `editor.app`, read by crates/nunchiro-core/src/projects/mod.rs before the older `editor-app` file. The
// list is the known editors the core finds installed (`editor_apps`), plus the system default. Remembered choice, else
// the default, after T3 Code's editorPreferences.ts (behaviour only; no code taken).
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { plainError } from '../errors';
import { editorApps } from '../files/open';
import type { T } from '../i18n';
import { Reset, Row, Sec, Select, WhyFix } from '../settings/shell/Row';
import { useScope } from '../settings/shell/scope';
import { useCoreFeature } from '../settings/useFeatureSetting';
import { registerSettingsSection } from './registry';

function EditorRow({ core, t }: { core: CoreClient; t: T }) {
  const { isRemote, localCore } = useScope();
  const targetCore = isRemote && localCore ? localCore : core;
  const [app, set, error, retry] = useCoreFeature('editor.app', '', targetCore);
  const [apps, setApps] = useState<string[]>([]);
  useEffect(() => {
    let live = true;
    editorApps(targetCore).then(
      (a) => live && setApps(a),
      () => {},
    );
    return () => void (live = false);
  }, [targetCore]);
  const label = t('field.editorApp');
  // A chosen app that is no longer installed stays listed, so the select shows what is stored.
  const shown = app && !apps.includes(app) ? [...apps, app] : apps;
  return (
    <Sec label={label}>
      <Row
        setting="editorApp"
        label={label}
        chip={isRemote ? <span className="sbar-local-tag">{t('settings.scope.thisMac')}</span> : undefined}
        desc={error ? <span role="alert" title={error}>{plainError(t, error)} {retry && <WhyFix label={t('settings.kit.retry')} run={retry} />}</span> : t('files.editorDesc')}
        reset={!isRemote && <Reset t={t} label={label} show={app !== ''} run={() => void set(null)} />}
        control={
          <Select value={app} label={label} disabled={isRemote} onChange={(v) => void set(v || null)}>
            <option value="">{t('files.editorDefault')}</option>
            {shown.map((a) => (
              <option key={a} value={a}>
                {a}
              </option>
            ))}
          </Select>
        }
      />
    </Sec>
  );
}

registerSettingsSection({ page: 'general', id: 'editor.app', order: 20, fields: [{ key: 'editorApp', at: '[data-row="editorApp"] select' }], render: ({ core, t }) => <EditorRow core={core} t={t} /> });
