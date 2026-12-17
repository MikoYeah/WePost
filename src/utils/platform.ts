export const isMac =
  typeof navigator !== 'undefined' &&
  /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent);

export const MOD_KEY = isMac ? '⌘' : 'Ctrl+';

export function formatShortcut(key: string): string {
  return isMac ? `⌘ ${key}` : `Ctrl + ${key}`;
}
