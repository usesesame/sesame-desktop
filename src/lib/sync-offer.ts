import { invoke } from '@tauri-apps/api/core'

export const SYNC_OFF_ON_OWN_SERVER =
  'Sesame Sync is turned off on this server, so this device cannot sync. Your vault on this device still works. If you run the server, turn Sync on in the server console. Otherwise ask whoever runs it to turn Sync on. After Sync is on, choose Check again.'

export const SYNC_OFF_ON_SESAME =
  'Sesame Sync is not open for this account yet, or Sesame has switched it off for now. Your vault on this device still works, and you can choose Check again at any time.'

export function syncOffText(ownServer: boolean): string {
  return ownServer ? SYNC_OFF_ON_OWN_SERVER : SYNC_OFF_ON_SESAME
}

export async function readSyncOffer(): Promise<boolean | null> {
  try {
    const offered = await invoke<boolean | null>('sync_server_offers_sync')
    return typeof offered === 'boolean' ? offered : null
  } catch {
    return null
  }
}
