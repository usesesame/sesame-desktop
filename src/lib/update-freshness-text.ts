import type { DesktopUpdateStatus } from './types'



export type UpdateSummary = {
  title: string
  detail: string
  footer: string
  unlockLine: string
  attention: boolean
  canInstall: boolean
  releasesLink: boolean
}

export function summarizeUpdates(input: {
  status: DesktopUpdateStatus | null
  enabled: boolean
  selfUpdates: boolean
  installed: string
}): UpdateSummary {
  const installed = input.installed || 'this build'
  const status = input.status
  const quiet = { unlockLine: '', attention: false, canInstall: false, releasesLink: false }
  const off = input.enabled ? null : 'Updates not checked'
  if (!status) {
    if (off) return { ...quiet, title: `Sesame ${installed}`, detail: 'Automatic update checks are off.', footer: off }
    const detail = input.selfUpdates ? '' : 'Sesame does not update itself on this system. Update it the way you installed it to get security fixes.'
    return { ...quiet, title: `Sesame ${installed}`, detail, footer: '' }
  }
  if (status.available && status.version) {
    return {
      title: `Sesame ${status.version} is ready to install`,
      detail: `You have ${installed}. Sesame restarts to finish, and the vault locks.${status.body ? ` ${status.body}` : ''}`,
      footer: 'Update ready',
      unlockLine: `Sesame ${status.version} is available. Update after you unlock.`,
      attention: true,
      canInstall: true,
      releasesLink: true,
    }
  }
  const freshness = status.freshness
  if (freshness?.state === 'newer_exists' && freshness.version) {
    const how = input.selfUpdates ? 'Download it from the releases page.' : 'Update it the way you installed Sesame.'
    return {
      title: `Sesame ${freshness.version} is available`,
      detail: `You have ${installed}. ${how}`,
      footer: 'Update available',
      unlockLine: `Sesame ${freshness.version} is available. ${how}`,
      attention: true,
      canInstall: false,
      releasesLink: true,
    }
  }
  if (!status.available && status.version && status.problem) {
    return {
      title: `Sesame ${status.version} is available`,
      detail: status.problem,
      footer: 'Update available',
      unlockLine: `Sesame ${status.version} is available on the releases page.`,
      attention: true,
      canInstall: false,
      releasesLink: true,
    }
  }
  if (!status.supported) {
    const advice = input.selfUpdates ? '' : ' Sesame does not update itself on this system, so update it the way you installed it to get security fixes.'
    return { ...quiet, title: `Sesame ${installed}`, detail: `${status.problem ?? ''}${advice}`.trim(), footer: off ?? '' }
  }
  const confirmedOn = freshness?.at ? new Date(freshness.at * 1000).toLocaleDateString(undefined, { dateStyle: 'medium' }) : ''
  if (freshness?.state === 'confirmed' && status.reached && !status.problem && off) {
    return { ...quiet, title: `Sesame ${installed}`, detail: `Automatic update checks are off. The newest release was confirmed on ${confirmedOn}.`, footer: off }
  }
  if (freshness?.state === 'confirmed' && status.reached && !status.problem) {
    return { ...quiet, title: `Sesame ${installed} is up to date`, detail: confirmedOn ? `The newest release was confirmed on ${confirmedOn}.` : '', footer: off ?? 'Up to date' }
  }
  if (freshness?.state === 'confirmed') {
    const why = status.problem ?? 'Sesame could not reach the update information just now.'
    return { ...quiet, title: `Sesame ${installed}`, detail: `${why} The newest release was last confirmed on ${confirmedOn}.`, footer: off ?? '' }
  }
  const detail = `${status.problem ?? 'Sesame could not reach the update information.'}${freshness?.at ? ` The newest release was last confirmed on ${confirmedOn}.` : ''} You can also look at the releases page.`
  return { ...quiet, releasesLink: true, title: 'Could not check for updates', detail, footer: off ?? 'Could not check for updates' }
}
