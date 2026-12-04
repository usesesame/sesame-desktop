import { invoke } from '@tauri-apps/api/core'

export const SYNC_OFF_ON_OWN_SERVER =
  'Sync is off on this server. Your vault here still works. Turn Sync on in the server console, or ask whoever runs the server. After Sync is on, choose Check again.'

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
