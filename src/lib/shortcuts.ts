export interface Shortcut {
  keys: string
  label: string
}

export const SHORTCUTS: readonly Shortcut[] = [
  { keys: 'Ctrl L', label: 'Lock the vault' },
  { keys: 'Ctrl F', label: 'Search within the current vault filters' },
  { keys: 'Ctrl K', label: 'Search every item' },
  { keys: '/', label: 'Search every item when no field is focused' },
  { keys: 'Ctrl J', label: 'Jump to the search results' },
  { keys: 'Ctrl N', label: 'Add a login' },
  { keys: 'Ctrl C', label: 'Copy the password, or the first hidden field of any other kind of item' },
  { keys: 'Ctrl Shift C', label: 'Copy the username' },
  { keys: 'Ctrl T', label: 'Copy the one-time code' },
  { keys: 'Ctrl O', label: "Open the selected login's site" },
  { keys: 'Ctrl E', label: 'Edit the selected item' },
]
