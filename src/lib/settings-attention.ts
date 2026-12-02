import type { SettingsTabId } from './settings-tabs'
import type { ServiceAccount, ServiceConnectionStatus } from './types'
import type { UpdateSummary } from './update-freshness-text'

export function settingsAttention(connection: ServiceConnectionStatus, account: ServiceAccount | null, updates: UpdateSummary): SettingsTabId[] {
  const sections: SettingsTabId[] = []
  if (connection.connected && !connection.serverAddress && account?.plan.state === 'payment_due') sections.push('account')
  if (updates.attention) sections.push('about')
  return sections
}
