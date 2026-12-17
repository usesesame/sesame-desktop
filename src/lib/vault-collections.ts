import type { Folder, ItemKind } from './types'
import { ITEM_KINDS, needsAttention, type VaultItem } from './vault-items'

export const FAVOURITES_FILTER = '$favourites'
export const RECENT_FILTER = '$recent'
export const ATTENTION_FILTER = '$attention'
export const UNFILED_FILTER = ''
const TAG_FILTER_PREFIX = 'tag:'

export function tagFilter(tag: string): string {
  return `${TAG_FILTER_PREFIX}${tag}`
}

export function tagFromFilter(filter: string | null): string | null {
  return filter?.startsWith(TAG_FILTER_PREFIX) ? filter.slice(TAG_FILTER_PREFIX.length) : null
}

const collections = [
  { id: FAVOURITES_FILTER, label: 'Favourites', matches: (item: VaultItem) => item.favourite },
  { id: RECENT_FILTER, label: 'Recently used', matches: (item: VaultItem) => Boolean(item.lastUsedAt) },
  { id: ATTENTION_FILTER, label: 'Needs attention', matches: needsAttention },
]

function collectionFor(filter: string) {
  return collections.find(({ id }) => id === filter)
}

export function displayedCollection(filter: string | null, items: VaultItem[]): string | null {
  const tag = tagFromFilter(filter)
  if (tag === null) return filter
  const key = tag.toLowerCase()
  for (const item of items) {
    const spelling = item.tags.find(candidate => candidate.toLowerCase() === key)
    if (spelling !== undefined) return tagFilter(spelling)
  }
  return filter
}

export function isFolderFilter(filter: string | null): boolean {
  return filter !== null && !collectionFor(filter) && tagFromFilter(filter) === null
}

export function collectionLabel(filter: string | null, folders: Folder[]): string | null {
  if (filter === null) return null
  if (filter === UNFILED_FILTER) return 'Unfiled'
  return collectionFor(filter)?.label ?? tagFromFilter(filter) ?? folders.find(({ id }) => id === filter)?.name ?? 'Collection'
}

export function filterOptions(items: VaultItem[], folders: Folder[], category: ItemKind | null) {
  const kinds = new Map<ItemKind, number>()
  const folderCounts = new Map<string, number>()
  const tags = new Map<string, { id: string; label: string; count: number }>()
  const builtins = collections.map(collection => ({ ...collection, count: 0 }))
  for (const item of items) {
    kinds.set(item.kind, (kinds.get(item.kind) ?? 0) + 1)
    const folder = item.folderId ?? UNFILED_FILTER
    folderCounts.set(folder, (folderCounts.get(folder) ?? 0) + 1)
    for (const option of builtins) if (option.matches(item)) option.count++
    if (!item.tags.length) continue
    const seen = new Set<string>()
    for (const tag of item.tags) {
      const key = tag.toLowerCase()
      if (seen.has(key)) continue
      seen.add(key)
      const option = tags.get(key)
      if (option) option.count++
      else tags.set(key, { id: tagFilter(tag), label: tag, count: 1 })
    }
  }
  return {
    types: [
      { id: null, plural: 'All types', count: items.length },
      ...ITEM_KINDS.filter(kind => kinds.has(kind.id) || kind.id === category)
        .map(kind => ({ ...kind, count: kinds.get(kind.id) ?? 0 })),
    ],
    sections: [
      { title: 'Collections', options: [{ id: null, label: 'All collections', count: items.length }, ...builtins] },
      { title: 'Folders', options: [
        ...folders.map(({ id, name }) => ({ id, label: name, count: folderCounts.get(id) ?? 0 })),
        { id: UNFILED_FILTER, label: 'Unfiled', count: folderCounts.get(UNFILED_FILTER) ?? 0 },
      ] },
      { title: 'Tags', options: [...tags.values()].sort((a, b) => titleCollator.compare(a.label, b.label)) },
    ],
  }
}

export function itemMatchesCollection(item: VaultItem, filter: string | null): boolean {
  if (filter === null) return true
  const collection = collectionFor(filter)
  if (collection) return collection.matches(item)
  const tag = tagFromFilter(filter)
  if (tag !== null) return item.tags.some((candidate) => candidate.toLowerCase() === tag.toLowerCase())
  if (filter === UNFILED_FILTER) return !item.folderId
  return item.folderId === filter
}

/** Orders the snapshot already carries; choosing one never widens what the webview holds. */
export const SORT_MODES = ['name', 'recent', 'updated', 'weakest'] as const
export type SortMode = (typeof SORT_MODES)[number]
export const DEFAULT_SORT_MODE: SortMode = 'name'

export function isSortMode(value: unknown): value is SortMode {
  return typeof value === 'string' && (SORT_MODES as readonly string[]).includes(value)
}

export const sortModeLabels: Record<SortMode, string> = {
  name: 'Name',
  recent: 'Recently used',
  updated: 'Recently changed',
  weakest: 'Weakest first',
}

const titleCollator = new Intl.Collator(undefined, { sensitivity: 'base' })

function byTitle(left: VaultItem, right: VaultItem): number {
  return titleCollator.compare(left.title, right.title)
}

export function sortCollectionItems(
  items: VaultItem[],
  filter: string | null,
  mode: SortMode = DEFAULT_SORT_MODE,
): VaultItem[] {
  const effective: SortMode = filter === RECENT_FILTER ? 'recent' : mode
  return [...items].sort((left, right) => {
    if (effective === 'recent') {
      const recent = (right.lastUsedAt ?? 0) - (left.lastUsedAt ?? 0)
      if (recent) return recent
      return byTitle(left, right)
    }
    if (effective === 'updated') {
      const updated = right.updatedAt - left.updatedAt
      if (updated) return updated
      return byTitle(left, right)
    }
    if (effective === 'weakest') {
      // A record without a password has nothing to score, so it sorts last.
      const weakest = (left.passwordScore ?? 101) - (right.passwordScore ?? 101)
      if (weakest) return weakest
      return byTitle(left, right)
    }
    if (left.favourite !== right.favourite) return left.favourite ? -1 : 1
    return byTitle(left, right)
  })
}

export const MAX_RECENT_ITEMS = 6

/** Ids only: never a second place vault data lives. */
export function rememberRecent(recent: string[], id: string, max = MAX_RECENT_ITEMS): string[] {
  if (!id) return recent
  return [id, ...recent.filter((entry) => entry !== id)].slice(0, max)
}
