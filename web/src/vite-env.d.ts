/// <reference types="vite/client" />

/** The build's short git sha, or "dev" (vite.config.ts `buildSha`). */
declare const __NUNCHIRO_BUILD__: string;

declare module 'virtual:i18n/*' {
  const files: Record<string, Record<string, string> | undefined>;
  export default files;
}
