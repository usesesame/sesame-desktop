export type PresenceIntent = 'reveal' | 'copy' | 'autotype' | 'enable-icons' | 'request-kit' | 'issue-kit' | 'reveal-field' | 'copy-field' | 'check-password' | 'unlock-note' | 'clear-activity' | 'shorten-activity' | 'set-pin' | 'turn-on-hello' | 'turn-off-hello' | 'turn-off-strict-presence' | 'link-account' | 'link-server' | 'disconnect-service' | 'scan-passwords' | 'delete-for-good' | 'merge-duplicates' | 'remove-attachment' | 'restore-recovery-copy' | 'resolve-conflict' | 'save-kit' | 'save-secret' | 'commit-import'

export const presenceCopy: Record<PresenceIntent, { heading: string; description: string; action: string }> = {
  reveal: {
    heading: 'Show this password',
    description: 'Sesame asks for your master password again before it reveals a saved password.',
    action: 'Show password',
  },
  copy: {
    heading: 'Copy this password',
    description: 'Sesame asks for your master password again before it copies a saved password. The password stays hidden.',
    action: 'Copy password',
  },
  'reveal-field': {
    heading: 'Show this value',
    description: 'Sesame asks for your master password again before it reveals a saved secret.',
    action: 'Show value',
  },
  'copy-field': {
    heading: 'Copy this value',
    description: 'Sesame asks for your master password again before it copies a saved secret. The value stays hidden.',
    action: 'Copy value',
  },
  'save-kit': {
    heading: 'Save your recovery kit',
    description: 'Enter your master password before choosing where to save the kit.',
    action: 'Choose file',
  },
  'save-secret': {
    heading: 'Save this secret',
    description: 'Enter your master password to save a new password, code, key or other hidden field.',
    action: 'Save',
  },
  'commit-import': {
    heading: 'Import these items',
    description: 'Enter your master password to add passwords and other secrets from this file.',
    action: 'Import',
  },
  'unlock-note': {
    heading: 'Remove the note lock',
    description: 'Sesame asks for your master password again before it removes the lock from a note, because the lock is what keeps the note hidden.',
    action: 'Remove lock',
  },
  'clear-activity': {
    heading: 'Clear the activity record',
    description: 'Sesame asks for your master password again before it clears the activity record, because the record is how you can see what left the vault.',
    action: 'Clear record',
  },
  'shorten-activity': {
    heading: 'Keep activity for less time',
    description: 'Sesame asks for your master password again before it removes older entries from the activity record, because the record is how you can see what left the vault.',
    action: 'Remove older entries',
  },
  'set-pin': {
    heading: 'Save this PIN',
    description: 'Sesame asks for your master password before it adds a PIN, because a PIN is another way to open the vault on this device.',
    action: 'Save PIN',
  },
  'turn-on-hello': {
    heading: 'Turn on Windows Hello unlock',
    description: 'Sesame asks for your master password before it adds Windows Hello, because it is another way to open the vault on this device.',
    action: 'Turn on',
  },
  'turn-off-hello': {
    heading: 'Turn off Windows Hello unlock',
    description: 'Sesame asks for your master password before it changes how this vault opens.',
    action: 'Turn off',
  },
  'turn-off-strict-presence': {
    heading: 'Stop asking before showing or copying',
    description: 'Enter your master password to turn this off. High-impact actions like exports and recovery kits still ask for it.',
    action: 'Turn off',
  },
  'link-account': {
    heading: 'Connect this desktop',
    description: 'Sesame asks for your master password before it links this desktop to a Sesame account.',
    action: 'Connect',
  },
  'link-server': {
    heading: 'Pair with this server',
    description: 'Sesame asks for your master password before it pairs this desktop with a server.',
    action: 'Pair',
  },
  'disconnect-service': {
    heading: 'Disconnect this desktop',
    description: 'Sesame asks for your master password before it removes the account connection from this device. Sync stops here until you connect again.',
    action: 'Disconnect',
  },
  'delete-for-good': {
    heading: 'Delete for good',
    description: 'Enter your master password. Items deleted for good cannot be restored.',
    action: 'Delete for good',
  },
  'merge-duplicates': {
    heading: 'Merge these logins',
    description: 'Enter your master password. Merging removes the other logins from your vault.',
    action: 'Merge',
  },
  'remove-attachment': {
    heading: 'Remove this attachment',
    description: 'Enter your master password. A removed attachment cannot be restored.',
    action: 'Remove',
  },
  'resolve-conflict': {
    heading: 'Keep the selected version',
    description: 'Enter your master password. The version you keep becomes your vault on every device, and Sesame saves a recovery copy of each here.',
    action: 'Keep version',
  },
  'restore-recovery-copy': {
    heading: 'Restore this recovery copy',
    description: 'Enter your master password. The copy replaces your vault, and Sesame keeps the current vault as a new copy.',
    action: 'Restore',
  },
  'check-password': {
    heading: 'Check this password',
    description: 'Sesame asks for your master password again before it checks a saved password against known breaches. Only the first five characters of its hash leave this device.',
    action: 'Check password',
  },
  'scan-passwords': {
    heading: 'Check passwords for breaches',
    description: 'Enter your master password to check every saved password. Only the first five characters of each hash leave this device.',
    action: 'Check passwords',
  },
  autotype: {
    heading: 'Type this login',
    description: 'Sesame asks for your master password again before it types a saved login into another window. Typing starts after a short countdown so you can switch to the field.',
    action: 'Start typing',
  },
  'enable-icons': {
    heading: 'Turn on website icons',
    description: 'Sesame asks for your master password before it turns on website icon downloads for this device.',
    action: 'Turn on',
  },
  'request-kit': {
    heading: 'Request a new recovery kit',
    description: 'Enter your master password. The new kit is ready in 72 hours, measured with servers on the internet, two of which must agree, rather than this computer\'s clock. Sesame shows a warning on every unlock until then so a request you did not make can be cancelled.',
    action: 'Request kit',
  },
  'issue-kit': {
    heading: 'Get your new recovery kit',
    description: 'Enter your master password. Sesame makes a new kit, and a new vault key if Sync is off. The old kit stops working, and PIN and Windows Hello turn off. Older backups still open with the old kit.',
    action: 'Get kit',
  },
}
