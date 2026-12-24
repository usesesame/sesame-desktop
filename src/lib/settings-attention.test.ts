import { expect, test } from 'vitest'
import { settingsAttention } from './settings-attention'
import { summarizeUpdates } from './update-freshness-text'
import type { ServiceAccount, ServiceConnectionStatus } from './types'

const hosted: ServiceConnectionStatus = { state: 'connected', connected: true, online: true, syncAvailable: true, browserHelperAvailable: false }
const quiet = summarizeUpdates({ status: null, enabled: true, selfUpdates: false, installed: '0.7.0' })
const newer = summarizeUpdates({ status: { available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' } }, enabled: true, selfUpdates: false, installed: '0.7.0' })
const plan = (state: ServiceAccount['plan']['state']): ServiceAccount => ({ billing: true, email: 'alex@example.test', plan: { state } })

test('only a failed payment on a Sesame account marks Account', () => {
  expect(settingsAttention(hosted, plan('payment_due'), quiet)).toEqual(['account'])
  for (const state of ['active', 'included', 'email_unverified', 'ended', 'none', 'unavailable'] as const) {
    expect(settingsAttention(hosted, plan(state), quiet), state).toEqual([])
  }
  expect(settingsAttention({ ...hosted, serverAddress: 'https://sync.example.test' }, plan('payment_due'), quiet)).toEqual([])
  expect(settingsAttention({ ...hosted, state: 'disconnected', connected: false }, plan('payment_due'), quiet)).toEqual([])
  expect(settingsAttention(hosted, null, quiet)).toEqual([])
})

test('a waiting update marks About Sesame', () => {
  expect(settingsAttention(hosted, null, newer)).toEqual(['about'])
  expect(settingsAttention(hosted, plan('payment_due'), newer)).toEqual(['account', 'about'])
})
