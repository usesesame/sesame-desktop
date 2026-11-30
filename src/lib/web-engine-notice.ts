import type { WebEngine } from './types'

export function outdatedWebEngine(engine: WebEngine | undefined): engine is WebEngine {
  return Boolean(engine) && !engine?.current
}

export const WEB_ENGINE_NOTICE_TITLE = 'Web engine out of date'

export type WebEngineNoticeStage = 'waiting' | 'showing' | 'done'

export function nextWebEngineNotice(stage: WebEngineNoticeStage, { unlocked, noticeTitle, engine }: { unlocked: boolean, noticeTitle: string | null, engine: WebEngine | undefined }): { stage: WebEngineNoticeStage, show: boolean } {
  if (stage === 'done' || !outdatedWebEngine(engine)) return { stage, show: false }
  if (stage === 'showing') {
    if (noticeTitle === WEB_ENGINE_NOTICE_TITLE) return { stage, show: false }
    return { stage: noticeTitle === null ? 'done' : 'waiting', show: false }
  }
  if (unlocked && noticeTitle === null) return { stage: 'showing', show: true }
  return { stage, show: false }
}

export function webEngineMessage(engine: WebEngine): string {
  if (engine.bundled) return `This copy of Sesame carries WebKitGTK ${engine.version}, which is older than ${engine.floor} and misses security fixes. Update Sesame.`
  return `This device's WebKitGTK is ${engine.version}. Sesame expects ${engine.floor} or newer, because older versions have flaws that crafted content can use to run code. Update your system, or use the Sesame AppImage, which carries its own.`
}
