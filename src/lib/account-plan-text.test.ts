import { describe, expect, it } from 'vitest'
import { describePlan } from './account-plan-text'
import type { ServiceAccount } from './types'

const now = 1_796_000_000
const later = now + 3 * 24 * 60 * 60
const earlier = now - 60 * 60

function account(plan: ServiceAccount['plan']): ServiceAccount {
  return { email: 'alex@example.test', billing: true, plan }
}

describe('the plan line', () => {
  it('names an active plan with its renewal or its end', () => {
    const renews = describePlan(account({ state: 'active', interval: 'yearly', renewsAt: later }), now)
    expect(renews.title).toBe('Sesame Sync, yearly')
    expect(renews.detail).toMatch(/^Renews on .+\.$/)
    expect(renews.action).toEqual({ label: 'Manage plan', page: 'billing', primary: false })
    const ends = describePlan(account({ state: 'active', interval: 'monthly', endsAt: later }), now)
    expect(ends.detail).toMatch(/^Ends on .+\. The vault on this computer stays\.$/)
  })

  it('makes a failed payment the one primary action and says when Sync stops', () => {
    const grace = describePlan(account({ state: 'payment_due', interval: 'monthly', graceEndsAt: later }), now)
    expect(grace.paymentDue).toBe(true)
    expect(grace.detail).toMatch(/^The last payment did not go through\. Sync stops sending changes on .+ unless the payment is updated\./)
    expect(grace.action).toEqual({ label: 'Update payment', page: 'billing', primary: true })
    const stopped = describePlan(account({ state: 'payment_due', interval: 'monthly', graceEndsAt: earlier }), now)
    expect(stopped.detail).toMatch(/so Sync no longer sends changes/)
    expect(describePlan(account({ state: 'payment_due' }), now).detail).toMatch(/so Sync no longer sends changes/)
  })

  it('gives every other state its own fixed line', () => {
    expect(describePlan(account({ state: 'included' }), now)).toMatchObject({ title: 'Sesame Sync', detail: 'Included with this account.', action: null, paymentDue: false })
    expect(describePlan(account({ state: 'email_unverified' }), now)).toMatchObject({ title: 'Email not verified', action: { page: 'account' } })
    expect(describePlan(account({ state: 'ended' }), now)).toMatchObject({ title: 'Sync plan ended', detail: '' })
    expect(describePlan(account({ state: 'none' }), now)).toMatchObject({ title: 'No Sync plan', detail: '' })
  })

  it('offers no billing page while billing is off, and still opens the account', () => {
    for (const state of ['active', 'payment_due', 'included', 'ended', 'none', 'unavailable'] as const) {
      const on = account({ state, interval: 'monthly', graceEndsAt: later })
      const off = describePlan({ ...on, billing: false }, now)
      expect(off, state).toEqual({ ...describePlan(on, now), action: null })
    }
    expect(describePlan({ ...account({ state: 'email_unverified' }), billing: false }, now).action).toEqual({ label: 'Open account', page: 'account', primary: false })
  })

  it('says until when an included plan lasts', () => {
    expect(describePlan(account({ state: 'included', endsAt: later }), now).detail).toMatch(/^Included with this account until .+\.$/)
  })

  it('never repeats its title in its detail', () => {
    for (const state of ['active', 'payment_due', 'included', 'email_unverified', 'ended', 'none', 'unavailable'] as const) {
      const line = describePlan(account({ state, interval: 'monthly', renewsAt: later, graceEndsAt: later }), now)
      if (line.detail) expect(line.detail.toLowerCase(), state).not.toContain(line.title.toLowerCase())
    }
  })

  it('never says there is no plan when it could not tell', () => {
    for (const state of ['unavailable', 'trialing'] as const) {
      const line = describePlan(account({ state: state as 'unavailable' }), now)
      expect(line.title).toBe('Plan details are not available right now')
      expect(line.action).toBeNull()
      expect(`${line.title} ${line.detail}`).not.toMatch(/no Sync plan/i)
    }
  })

  it('writes no date that did not arrive', () => {
    expect(describePlan(account({ state: 'active', interval: 'monthly' }), now).detail).toBe('')
    for (const line of [describePlan(account({ state: 'active' }), now), describePlan(account({ state: 'payment_due' }), now)]) {
      expect(line.detail).not.toMatch(/Invalid Date|NaN|1970/)
    }
  })
})
