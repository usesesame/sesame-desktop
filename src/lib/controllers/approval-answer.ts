import type { ApprovalAnswer } from '../types'
import type { FeedbackController } from './feedback-controller'

export const NOT_CONFIRMED_NOTICE = { title: 'Not confirmed', message: 'The request is still waiting.' }
export const DECLINED_AFTER_TRIES_NOTICE = { title: 'Request declined', message: 'Sesame stopped asking after three dialogs.' }

export function keepsWaiting(feedback: Pick<FeedbackController, 'showNotice'>, answer: ApprovalAnswer, approving: boolean): boolean {
  if (answer === 'waiting') {
    feedback.showNotice(NOT_CONFIRMED_NOTICE.title, NOT_CONFIRMED_NOTICE.message)
    return true
  }
  if (answer === 'declined' && approving) feedback.showNotice(DECLINED_AFTER_TRIES_NOTICE.title, DECLINED_AFTER_TRIES_NOTICE.message)
  return false
}
