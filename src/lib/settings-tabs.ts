export const SETTINGS_TABS = [
  { id: 'general', label: 'General', icon: 'monitor' },
  { id: 'security', label: 'Security', icon: 'lock' },
  { id: 'account', label: 'Account', icon: 'user' },
  { id: 'sync', label: 'Sync', icon: 'refresh' },
  { id: 'browser', label: 'Browser', icon: 'browser' },
  { id: 'extras', label: 'Extras', icon: 'plus' },
  { id: 'data', label: 'Data', icon: 'folder' },
  { id: 'about', label: 'About Sesame', icon: 'info' },
] as const

export type SettingsTabId = (typeof SETTINGS_TABS)[number]['id']
