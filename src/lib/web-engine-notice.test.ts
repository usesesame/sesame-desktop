import { describe, expect, it } from 'vitest'
import { nextWebEngineNotice, outdatedWebEngine, WEB_ENGINE_NOTICE_TITLE, webEngineMessage, type WebEngineNoticeStage } from './web-engine-notice'

describe('web engine notice', () => {
  it('only reports an engine below the floor', () => {
    expect(outdatedWebEngine(undefined)).toBe(false)
    expect(outdatedWebEngine({ version: '2.54.3', floor: '2.54.3', current: true, bundled: false })).toBe(false)
    expect(outdatedWebEngine({ version: '2.52.6', floor: '2.54.3', current: false, bundled: false })).toBe(true)
  })

  it('points a system engine at an update or the AppImage', () => {
    expect(webEngineMessage({ version: '2.52.6', floor: '2.54.3', current: false, bundled: false })).toBe("This device's WebKitGTK is 2.52.6. Sesame expects 2.54.3 or newer, because older versions have flaws that crafted content can use to run code. Update your system, or use the Sesame AppImage, which carries its own.")
  })

  it('points a bundled engine at a Sesame update', () => {
    expect(webEngineMessage({ version: '2.52.6', floor: '2.54.3', current: false, bundled: true })).toBe('This copy of Sesame carries WebKitGTK 2.52.6, which is older than 2.54.3 and misses security fixes. Update Sesame.')
  })

  it('shows once after unlock and again if another notice replaced it before it was read', () => {
    const engine = { version: '2.52.6', floor: '2.54.3', current: false, bundled: false }
    const step = (stage: WebEngineNoticeStage, unlocked: boolean, noticeTitle: string | null) => nextWebEngineNotice(stage, { unlocked, noticeTitle, engine })
    expect(step('waiting', false, null)).toEqual({ stage: 'waiting', show: false })
    expect(step('waiting', true, 'Vault set up')).toEqual({ stage: 'waiting', show: false })
    expect(step('waiting', true, null)).toEqual({ stage: 'showing', show: true })
    expect(step('showing', true, WEB_ENGINE_NOTICE_TITLE)).toEqual({ stage: 'showing', show: false })
    expect(step('showing', true, 'Vault set up')).toEqual({ stage: 'waiting', show: false })
    expect(step('showing', true, null)).toEqual({ stage: 'done', show: false })
    expect(step('done', true, null)).toEqual({ stage: 'done', show: false })
  })

  it('never shows for a current engine or a platform without one', () => {
    expect(nextWebEngineNotice('waiting', { unlocked: true, noticeTitle: null, engine: undefined })).toEqual({ stage: 'waiting', show: false })
    expect(nextWebEngineNotice('waiting', { unlocked: true, noticeTitle: null, engine: { version: '2.54.3', floor: '2.54.3', current: true, bundled: false } })).toEqual({ stage: 'waiting', show: false })
  })
})
