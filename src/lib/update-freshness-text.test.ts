import type { DesktopUpdateStatus } from './types'
import { describe, expect, it } from 'vitest'
import { summarizeUpdates } from './update-freshness-text'

const at = 1_800_000_000

describe('the update summary', () => {
  const base = { enabled: true, installed: '0.7.0' }
  const reached = (freshness: DesktopUpdateStatus['freshness']): DesktopUpdateStatus => ({ available: false, reached: true, supported: true, freshness })
  const missed = (freshness: DesktopUpdateStatus['freshness']): DesktopUpdateStatus => ({ available: false, reached: false, supported: true, freshness, problem: 'offline' })

  it('gives each state one footer, and only a newer version gets an unlock line and a dot', () => {
    const cases: Array<[string, Parameters<typeof summarizeUpdates>[0], string, boolean]> = [
      ['manifest update', { ...base, selfUpdates: true, status: { available: true, reached: true, supported: true, version: '0.7.1' } }, 'Update ready', true],
      ['newer on Linux', { ...base, selfUpdates: false, status: reached({ state: 'newer_exists', version: '0.7.1' }) }, 'Update available', true],
      ['confirmed this time', { ...base, selfUpdates: false, status: reached({ state: 'confirmed', at }) }, '', false],
      ['stored confirmation only', { ...base, selfUpdates: false, status: missed({ state: 'confirmed', at }) }, '', false],
      ['stored confirmation expired', { ...base, selfUpdates: false, status: missed({ state: 'unconfirmed', at }) }, 'Could not check for updates', false],
      ['never reached', { ...base, selfUpdates: false, status: missed({ state: 'unconfirmed' }) }, 'Could not check for updates', false],
      ['manifest only, nothing signed', { ...base, selfUpdates: true, status: { available: false, reached: false, supported: true, problem: 'offline' } }, 'Could not check for updates', false],
      ['switch off', { ...base, enabled: false, selfUpdates: false, status: null }, 'Updates not checked', false],
      ['not checked yet', { ...base, selfUpdates: false, status: null }, '', false],
    ]
    for (const [name, input, footer, newer] of cases) {
      const summary = summarizeUpdates(input)
      expect(summary.footer, name).toBe(footer)
      expect(summary.attention, name).toBe(newer)
      expect(Boolean(summary.unlockLine), name).toBe(newer)
    }
  })

  it('says up to date only when this check reached the statement', () => {
    for (const status of [missed({ state: 'confirmed', at }), missed({ state: 'unconfirmed', at }), missed(undefined), { available: false, reached: false, supported: true } as DesktopUpdateStatus]) {
      const summary = summarizeUpdates({ ...base, selfUpdates: true, status })
      expect(`${summary.title} ${summary.detail} ${summary.footer}`).not.toMatch(/up to date/i)
    }
    const stored = summarizeUpdates({ ...base, selfUpdates: false, status: missed({ state: 'confirmed', at }) })
    expect(stored.detail).toMatch(/^offline The newest release was last confirmed on .+\.$/)
  })

  it('tells Linux to update the way Sesame was installed and offers no install', () => {
    const summary = summarizeUpdates({ ...base, selfUpdates: false, status: reached({ state: 'newer_exists', version: '0.7.1' }) })
    expect(summary.unlockLine).toBe('Sesame 0.7.1 is available. Update it the way you installed Sesame.')
    expect(summary.canInstall).toBe(false)
  })

  it('offers the install only for a verified manifest update', () => {
    expect(summarizeUpdates({ ...base, selfUpdates: true, status: { available: true, reached: true, supported: true, version: '0.7.1' } }).canInstall).toBe(true)
    expect(summarizeUpdates({ ...base, selfUpdates: true, status: reached({ state: 'newer_exists', version: '0.7.1' }) }).canInstall).toBe(false)
  })

  it('shows only its own words for an update, whatever text the manifest carried', () => {
    const status = { available: true, reached: true, supported: true, version: '0.7.1', body: 'Sign in at https://phish.example', notes: 'Sign in at https://phish.example' }
    const summary = summarizeUpdates({ ...base, selfUpdates: true, status })
    expect(summary.detail).toBe('You have 0.7.0. Sesame restarts to finish, and the vault locks.')
    expect(JSON.stringify(summary)).not.toContain('phish')
  })

  it('keeps the footer on Updates not checked while the switch is off, whatever a check said', () => {
    for (const status of [reached({ state: 'confirmed', at }), missed({ state: 'unconfirmed', at })]) {
      expect(summarizeUpdates({ ...base, enabled: false, selfUpdates: false, status }).footer).toBe('Updates not checked')
    }
    expect(summarizeUpdates({ ...base, enabled: false, selfUpdates: false, status: reached({ state: 'newer_exists', version: '0.7.1' }) }).footer).toBe('Update available')
  })

  it('links to the releases page whenever its text sends people there', () => {
    for (const status of [reached({ state: 'newer_exists', version: '0.7.1' }), missed({ state: 'unconfirmed', at }), missed(undefined)]) {
      const summary = summarizeUpdates({ ...base, selfUpdates: true, status })
      expect(summary.detail).toMatch(/releases page/)
      expect(summary.releasesLink).toBe(true)
    }
    expect(summarizeUpdates({ ...base, selfUpdates: false, status: reached({ state: 'confirmed', at }) }).releasesLink).toBe(false)
  })

  it('names the build, not the connection, when the build cannot confirm', () => {
    const summary = summarizeUpdates({ ...base, selfUpdates: true, status: { available: false, reached: false, supported: false, problem: 'This Sesame build cannot confirm whether it is up to date.' } })
    expect(summary.footer).toBe('')
    expect(summary.detail).toBe('This Sesame build cannot confirm whether it is up to date.')
    expect(summary.detail).not.toMatch(/connection/)
  })

  it('never says up to date beside a refused manifest', () => {
    const summary = summarizeUpdates({ ...base, selfUpdates: true, status: { available: false, reached: true, supported: true, freshness: { state: 'confirmed', at }, problem: 'The update receipt did not verify.' } })
    expect(`${summary.title} ${summary.footer}`).not.toMatch(/up to date/i)
    expect(summary.detail).toMatch(/^The update receipt did not verify\. /)
  })

  it('names a signed update the install check refused and offers the releases page, not an install', () => {
    const status: DesktopUpdateStatus = { available: false, reached: true, supported: true, version: '0.7.1', problem: 'The update information Sesame received is more than 30 days old.', freshness: { state: 'unconfirmed', at } }
    const summary = summarizeUpdates({ ...base, selfUpdates: true, status })
    expect(summary).toMatchObject({ title: 'Sesame 0.7.1 is available', footer: 'Update available', attention: true, canInstall: false, releasesLink: true })
    expect(summary.detail).toContain('more than 30 days old')
    expect(summary.unlockLine).toBe('Sesame 0.7.1 is available on the releases page.')
  })

  it('names the version from a build that cannot confirm updates', () => {
    const status: DesktopUpdateStatus = { available: false, reached: true, supported: false, version: '0.7.1', problem: "This build can't verify updates. Download the new version from the website." }
    const summary = summarizeUpdates({ ...base, selfUpdates: true, status })
    expect(summary).toMatchObject({ title: 'Sesame 0.7.1 is available', canInstall: false, releasesLink: true })
  })

  it('shows nothing tried before the first check returns', () => {
    const summary = summarizeUpdates({ ...base, selfUpdates: false, status: null })
    expect(summary.footer).toBe('')
    expect(summary.title).toBe('Sesame 0.7.0')
    expect(summary.detail).not.toMatch(/could not/i)
  })

  it('never says is up to date while the switch is off, and dates what it knows', () => {
    const summary = summarizeUpdates({ ...base, enabled: false, selfUpdates: false, status: reached({ state: 'confirmed', at }) })
    expect(summary.title).toBe('Sesame 0.7.0')
    expect(summary.detail).toMatch(/^Automatic update checks are off\. The newest release was confirmed on .+\.$/)
  })

  it('keeps the update advice on a Linux build that cannot confirm', () => {
    const summary = summarizeUpdates({ ...base, selfUpdates: false, status: { available: false, reached: false, supported: false, problem: 'This Sesame build cannot confirm whether it is up to date.' } })
    expect(summary.detail).toMatch(/update it the way you installed it/)
  })
})
