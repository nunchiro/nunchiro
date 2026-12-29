// The commands that hooks run, in groups by the event and the tool that start them, in the order of a session. The question
// before "on" (TurnOnSheet.tsx) and an open hook row (extension-files.tsx) show the same groups.
import type { T } from '../i18n';
import type { HookLine } from './extension-files';
import './turn-on.css';

/** An event without words here comes last, under its own name. */
const EVENTS = ['SessionStart', 'UserPromptSubmit', 'PreToolUse', 'PostToolUse', 'PermissionRequest', 'Notification', 'Stop', 'SubagentStart', 'SubagentStop', 'PreCompact', 'PostCompact'] as const;
const known = (g: HookLine[]) => EVENTS.find((e) => e === g[0].event);
const place = (g: HookLine[]) => {
  const event = known(g);
  return event ? EVENTS.indexOf(event) : EVENTS.length;
};
/** The program of a command, quotes and all; the rest is its arguments. */
const PROGRAM = /^(?:"[^"]*"|'[^']*'|[^\s"'])+/;

function groups(lines: HookLine[]) {
  const by = new Map<string, HookLine[]>();
  for (const l of lines) {
    const key = JSON.stringify([l.event, l.matcher]);
    by.set(key, [...(by.get(key) ?? []), l]);
  }
  return [...by.values()].sort((a, b) => place(a) - place(b));
}

/** `short` gives the text to show for a command; the whole command is then in the tooltip. */
export function HookGroups({ t, lines, short }: { t: T; lines: HookLine[]; short?: (command: string) => string }) {
  return (
    <>
      {groups(lines).map((g) => {
        const { event, matcher } = g[0];
        const when = known(g);
        return (
          <div key={JSON.stringify([event, matcher])} className="tn-g">
            <h3>
              <b className={when ? undefined : 'mono'}>{when ? t(`turnOn.when.${when}`) : event}</b>
              {matcher && matcher !== '*' && <span className="tn-m">{matcher}</span>}
              {when && <span className="tn-e mono">{event}</span>}
              {!short && <span className="tn-n">{g.length}</span>}
            </h3>
            <ul>
              {g.map(({ command }, i) => {
                const text = short ? short(command) : command;
                const program = PROGRAM.exec(text)?.[0] ?? '';
                return (
                  <li key={i} className="mono" title={short && command}>
                    <b>{program}</b>
                    {text.slice(program.length)}
                  </li>
                );
              })}
            </ul>
          </div>
        );
      })}
    </>
  );
}
