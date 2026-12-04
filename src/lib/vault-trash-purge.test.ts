// @vitest-environment jsdom
import { expect, test, vi } from 'vitest'

const core = vi.hoisted(() => {
  ;(window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {}
  return { invoke: vi.fn() }
})

vi.mock('@tauri-apps/api/core', () => core)
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }))

const { deleteTrashedItem, emptyTrash } = await import('./vault')

test('delete for good names the entry by id and deletion time', async () => {
  core.invoke.mockResolvedValue({ trash: [] })
  await deleteTrashedItem('fictional-card', 1_796_000_000)
  expect(core.invoke).toHaveBeenLastCalledWith('delete_trashed_item', { id: 'fictional-card', deletedAt: 1_796_000_000 })
})

test('empty trash sends only the id and deletion time of each shown entry, which is all the command accepts', async () => {
  core.invoke.mockResolvedValue({ trash: [] })
  await emptyTrash([
    { id: 'fictional-card', kind: 'card', deletedAt: 1_796_000_000 },
    { id: 'fictional-note', kind: 'secure_note', deletedAt: 1_796_000_100 },
  ] as never)
  expect(core.invoke).toHaveBeenLastCalledWith('empty_trash', {
    entries: [
      { id: 'fictional-card', deletedAt: 1_796_000_000 },
      { id: 'fictional-note', deletedAt: 1_796_000_100 },
    ],
  })
})
