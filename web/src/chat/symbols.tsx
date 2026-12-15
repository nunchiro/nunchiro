import { isSafeIconDataUrl } from './openApps';

// The four tool symbols (design book v0.5), shared by the composer menu and Settings > Extensions: a command is the
// terminal prompt ">_", a skill the open playbook, a plugin the diagonal plug, MCP the interlocking arc. 1.5 px strokes on
// a 16-unit box; colour comes from the CSS class (`--tool-*`).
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

export const AppSym = ({ size = 16 }: { size?: number }) => (
  <svg className="app-sym" width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <rect x="2.25" y="2.75" width="11.5" height="10.5" rx="2.2" />
    <path d="M2.5 6h11" />
  </svg>
);

export const AppIcon = ({ iconDataUrl, size = 16 }: { iconDataUrl?: string; size?: number }) =>
  isSafeIconDataUrl(iconDataUrl) ? <img className="app-ic" src={iconDataUrl} width={size} height={size} alt="" aria-hidden="true" /> : <AppSym size={size} />;

export const PluginSym = () => (
  <svg className="sym sym-plugin" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d="M10.8 2.4 8.6 4.6M13.6 5.2 11.4 7.4M6.5 3.8l5.7 5.7-1.6 1.6a3.2 3.2 0 0 1-4.5 0l-1.2-1.2a3.2 3.2 0 0 1 0-4.5l1.6-1.6ZM5.2 10.8 2.5 13.5" />
  </svg>
);

export const McpSym = () => (
  <svg className="sym sym-mcp" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d="M2.5 9.8 7 5.3a2.1 2.1 0 0 1 3 3L6.8 11.5M6.2 12.1l4.5-4.5a2.1 2.1 0 1 1 3 3l-2.6 2.6M10.2 13.4l2.3-2.3" />
  </svg>
);
