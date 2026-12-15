import { expect, test } from 'vitest'
import { saveLogin, searchItems, setItemFavourite, unlockVault } from './vault'

test('the preview matches a username and site together without matching password text', async () => {
  const { id } = await saveLogin({
    title: 'Example', username: 'alex@studio.test', url: 'https://northwind.example', password: 'fictional-canary',
    urls: [], tags: [], email: '', folder: '', backupCodes: [], keepBackupCodes: false,
    recoveryEmail: '', recoveryPhone: '', recoveryNotApplicable: false, notes: '',
  })
  expect(await searchItems('studio.test NORTHWIND')).toContain(id)
  expect(await searchItems('fictional-canary')).not.toContain(id)
})

test('changing a preview favourite publishes a new snapshot for the filtered list', async () => {
  const snapshot = await unlockVault({ masterPassword: '' })
  const { id, favourite } = snapshot.entries[0]
  const next = await setItemFavourite(id, !favourite)
  expect(next).not.toBe(snapshot)
  expect(next.entries[0].favourite).toBe(!favourite)
})
