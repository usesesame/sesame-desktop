import { expect, test } from 'vitest'
import type { LoginCard } from './types'
import { normaliseLoginCard } from './vault'

test('invalid saved websites are editable but cannot be opened', () => {
  const url = 'https://['
  const urls = [url, 'https://user@site.test', 'https://other.test']
  const card = normaliseLoginCard({ url, urls } as LoginCard)
  expect(card.url).toBe('')
  expect(card.urls).toEqual(['', 'https://other.test'])
  expect(card.editorAddresses).toEqual({ url, urls: urls.slice(1) })
})
