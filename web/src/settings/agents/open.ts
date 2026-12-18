// V2-4b: anything in the window can ask for Settings > Providers (ticket 391), optionally with one agent's card (a problem card's
// "Fix command", the picker's "Add or manage agents…"). App opens the Settings tab and passes the request on.
export const AGENTS_EVENT = 'nunchiro:agents';
/** Ticket 372: Settings opened on Usage (the status bar's limit chip). */
export const USAGE_EVENT = 'nunchiro:usage';
export const openUsage = (): void => void window.dispatchEvent(new CustomEvent(USAGE_EVENT));
/** OD28-01f: the status bar's Usage popover (chrome/UsageBlock.tsx), which cancels the event when it opens; with no usage
 *  block in the window, Settings on Usage. */
export const USAGE_POPOVER_EVENT = 'nunchiro:usage.popover';
export const openUsagePopover = (): void => void (window.dispatchEvent(new CustomEvent(USAGE_POPOVER_EVENT, { cancelable: true })) && openUsage());
/** Ticket 197's app-menu event (settings/useAppSettings.ts): Settings on the page it was last on. */
export const openSettings = (): void => void window.dispatchEvent(new CustomEvent('nunchiro:settings'));
export const openAgents = (name?: string): void => void window.dispatchEvent(new CustomEvent(AGENTS_EVENT, { detail: { name } }));
/** Ticket 872: Settings opened on one page, focused on one field (a `FIELDS` key), from anywhere in the window. Ticket 993:
 *  `at` finds a field that is in no list (Providers' Use switch, from the Schedules widget's form). */
export const SETTING_EVENT = 'nunchiro:settings.field';
export const openSetting = (page: string, key: string, at?: string): void => void window.dispatchEvent(new CustomEvent(SETTING_EVENT, { detail: { page, key, at } }));
export const HANDS_EVENT = 'nunchiro:hands';
export const openHands = (): void => void window.dispatchEvent(new CustomEvent(HANDS_EVENT));
