// The composer menu's leading symbols (design book v0.5): a command is the terminal prompt ">_" in the command tint, a
// skill the open playbook in the skill tint. 1.5 px strokes on a 16-unit box; colour comes from the CSS class.
export const CmdSym = () => (
  <svg className="sym sym-cmd" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d="M3 4.5 6.5 8 3 11.5" />
    <path d="M8.5 11.5h4.5" />
  </svg>
);

export const SkillSym = () => (
  <svg className="sym sym-skill" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d="M8 4.6C6.6 3.7 4.6 3.3 2.5 3.4v8.4c2.1-.1 4.1.3 5.5 1.2 1.4-.9 3.4-1.3 5.5-1.2V3.4c-2.1-.1-4.1.3-5.5 1.2Z" />
    <path d="M8 4.6V13" />
  </svg>
);
