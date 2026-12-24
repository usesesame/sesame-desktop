import type { ServiceAccount } from './types'

export type PlanLine = {
  title: string
  detail: string
  action: { label: string; page: 'account' | 'billing'; primary: boolean } | null
  paymentDue: boolean
}

function day(seconds: number): string {
  return new Date(seconds * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'long', year: 'numeric' })
}

export function describePlan(account: ServiceAccount, nowSeconds = Date.now() / 1000): PlanLine {
  const line = planLine(account, nowSeconds)
  return line.action?.page === 'billing' && !account.billing ? { ...line, action: null } : line
}

function planLine(account: ServiceAccount, nowSeconds: number): PlanLine {
  const plan = account.plan
  const named = plan.interval ? `Sesame Sync, ${plan.interval}` : 'Sesame Sync'
  const manage = { label: 'Manage plan', page: 'billing' as const, primary: false }
  switch (plan.state) {
    case 'active':
      if (plan.endsAt) return { title: named, detail: `Ends on ${day(plan.endsAt)}. The vault on this computer stays.`, action: manage, paymentDue: false }
      return { title: named, detail: plan.renewsAt ? `Renews on ${day(plan.renewsAt)}.` : '', action: manage, paymentDue: false }
    case 'payment_due': {
      const stillSyncing = plan.graceEndsAt !== undefined && plan.graceEndsAt !== null && plan.graceEndsAt > nowSeconds
      const detail = stillSyncing
        ? `The last payment did not go through. Sync stops sending changes on ${day(plan.graceEndsAt as number)} unless the payment is updated. The vault on this computer is not affected.`
        : 'The last payment did not go through, so Sync no longer sends changes. Update the payment to start again. The vault on this computer is not affected.'
      return { title: named, detail, action: { label: 'Update payment', page: 'billing', primary: true }, paymentDue: true }
    }
    case 'included':
      return { title: 'Sesame Sync', detail: plan.endsAt ? `Included with this account until ${day(plan.endsAt)}.` : 'Included with this account.', action: null, paymentDue: false }
    case 'email_unverified':
      return { title: 'Email not verified', detail: 'Verify the email address of this account to use Sesame Sync.', action: { label: 'Open account', page: 'account', primary: false }, paymentDue: false }
    case 'ended':
      return { title: 'Sync plan ended', detail: '', action: { label: 'See Sync plans', page: 'billing', primary: false }, paymentDue: false }
    case 'none':
      return { title: 'No Sync plan', detail: '', action: { label: 'See Sync plans', page: 'billing', primary: false }, paymentDue: false }
    default:
      return { title: 'Plan details are not available right now', detail: '', action: null, paymentDue: false }
  }
}
