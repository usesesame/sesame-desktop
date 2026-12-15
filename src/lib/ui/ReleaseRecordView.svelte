<script lang="ts">
  import { onDestroy, onMount } from 'svelte'
  import SelectMenu from './SelectMenu.svelte'
  import ReleaseRecordRows from './ReleaseRecordRows.svelte'
  import ReleaseRecordSetting from './ReleaseRecordSetting.svelte'
  import { getReleaseRecord, onReleaseRecordChanged } from '../release-record-api'
  import { RECORD_SCOPE_TEXT, activityItemFilter, groupByDay, itemTitle, longDate, statusNotice, type TitleLookup } from '../release-record'
  import type { ReleaseEntryView, ReleaseRecordStatus } from '../types'

  export let titleFor: TitleLookup
  export let onOpenItem: (itemId: string) => void = () => {}
  export let onClear: (done: () => void) => Promise<void> = async () => {}
  export let onSetRetention: (days: number, done: (status: ReleaseRecordStatus) => void) => Promise<void> = async () => {}

  const PAGE = 200
  const filterOptions = [
    { value: 'all', label: 'All activity' },
    { value: 'refused', label: 'Refused and unanswered' },
  ]

  let filter = 'all'
  let entries: ReleaseEntryView[] = []
  let total = 0
  let status: ReleaseRecordStatus | null = null
  let requestId = 0
  let loading = true
  let failed = ''
  let unlisten: (() => void) | null = null

  async function load(limit = PAGE) {
    const request = ++requestId
    try {
      const page = await getReleaseRecord({ refusedOnly: filter === 'refused', limit, itemId: $activityItemFilter?.itemId })
      if (request !== requestId) return
      entries = page.entries
      total = page.total
      status = page.status
      failed = ''
    } catch (error) {
      if (request !== requestId) return
      failed = error instanceof Error ? error.message : 'Sesame could not read the activity record.'
    } finally {
      if (request === requestId) loading = false
    }
  }

  function clearItemFilter() {
    loading = true
    activityItemFilter.set(null)
    void load()
  }

  function setFilter(next: string) {
    if (filter === next) return
    loading = true
    filter = next
    void load()
  }

  onMount(() => {
    void load()
    void onReleaseRecordChanged(() => void load(Math.max(PAGE, entries.length))).then((stop) => { unlisten = stop })
  })

  onDestroy(() => {
    unlisten?.()
    activityItemFilter.set(null)
  })

  $: days = groupByDay(entries)
  $: notice = statusNotice(status)
</script>

<section class="activity-view">
  <header class="view-header">
    <div>
      <h2>Activity</h2>
      {#if status?.startsAt}<p>Since {longDate(status.startsAt)}</p>{/if}
    </div>
    <SelectMenu label="Show" value={filter} options={filterOptions} onChange={setFilter} />
  </header>

  {#if notice}<p class="activity-notice" role="status">{notice}</p>{/if}
  {#if $activityItemFilter}
    <p class="activity-scope-line">Showing activity for {itemTitle($activityItemFilter, titleFor)}. <button type="button" class="text-button" on:click={clearItemFilter}>Show all activity</button></p>
  {/if}

  {#if failed}
    <p class="activity-empty" role="alert">{failed}</p>
  {:else if loading}
    <p class="activity-empty" aria-live="polite">Reading the activity record.</p>
  {:else if !entries.length}
    <p class="activity-empty">{filter === 'refused' ? 'No refused or unanswered requests are in the record.' : 'Nothing has left the vault since the record began.'}</p>
    {#if filter === 'refused'}<button type="button" class="text-button" on:click={() => setFilter('all')}>{$activityItemFilter ? 'Clear request filter' : 'Show all activity'}</button>{/if}
  {:else}
    <ul class="activity-list" aria-label="Activity">
      {#each days as day (day.key)}
        <li class="activity-day">
          <div class="activity-day-heading"><h3>{day.label}</h3><span>{day.entries.length} {day.entries.length === 1 ? 'event' : 'events'}</span></div>
          <ReleaseRecordRows entries={day.entries} {titleFor} {onOpenItem} />
        </li>
      {/each}
    </ul>
    {#if total > entries.length}
      <button type="button" class="text-button activity-more" on:click={() => void load(entries.length + PAGE)}>Show older activity</button>
    {/if}
  {/if}

  <div class="activity-settings">
    <ReleaseRecordSetting {onClear} {onSetRetention} />
  </div>

  <div class="activity-scope">
    <h3>About this list</h3>
    {#each RECORD_SCOPE_TEXT as paragraph (paragraph)}<p>{paragraph}</p>{/each}
  </div>
</section>
