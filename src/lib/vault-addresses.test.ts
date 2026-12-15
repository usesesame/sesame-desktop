import { expect, test } from 'vitest'
import type { LoginCard } from './types'
import { normaliseLoginCard } from './vault'

test('invalid saved websites are editable but cannot be opened', () => {
  const url = 'https://['
  const urls = [url, 'https://user@site.test', 'https://other.test']
  const card = normaliseLoginCard({ url, urls } as LoginCard)
  expect(card.url).toBe('')
  expect(card.urls).toEqual(['', 'https://other.test'])
  expect(card.editorAddresses).toEqual(urls)
})

test('both forms of the saved list preserve the first extra address', () => {
  const other = 'https://other.test'
  for (const url of ['', 'https://site.test']) {
    for (const urls of [[other], [url, other]]) {
      const card = normaliseLoginCard({ url, urls } as LoginCard)
      expect(card.urls).toEqual([url, other])
      expect(card.editorAddresses).toEqual([url, other])
    }
  }
  expect(normaliseLoginCard({ url: 'https://ba\tnk.test', urls: [] as string[] } as LoginCard).url).toBe('')
})
