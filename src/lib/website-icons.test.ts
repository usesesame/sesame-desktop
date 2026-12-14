import { afterEach, describe, expect, it, vi } from 'vitest'

const vaultApi = vi.hoisted(() => ({
  getWebsiteIcon: vi.fn<(site: string) => Promise<string | null>>(),
  clearWebsiteIconCache: vi.fn<() => Promise<void>>(),
}))

vi.mock('./vault', () => vaultApi)

const { clearCachedWebsiteIcons, loadWebsiteIcon } = await import('./website-icons')

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((res) => {
    resolve = res
  })
  return { promise, resolve }
}

afterEach(async () => {
  vaultApi.clearWebsiteIconCache.mockResolvedValue(undefined)
  await clearCachedWebsiteIcons()
  vaultApi.getWebsiteIcon.mockReset()
  vaultApi.clearWebsiteIconCache.mockReset()
})

describe('website icon queue', () => {
  it('limits concurrent fetches to four and deduplicates in-flight requests for the same site', async () => {
    const inFlight = new Map<string, ReturnType<typeof deferred<string | null>>>()
    let active = 0
    let maxActive = 0

    vaultApi.getWebsiteIcon.mockImplementation((site) => {
      active += 1
      maxActive = Math.max(maxActive, active)
      const pending = deferred<string | null>()
      inFlight.set(site, pending)
      return pending.promise.finally(() => {
        active -= 1
      })
    })

    const duplicateA = loadWebsiteIcon(' Alpha.Example ')
    const duplicateB = loadWebsiteIcon('alpha.example')
    const others = ['beta.example', 'gamma.example', 'delta.example', 'epsilon.example', 'zeta.example'].map((site) =>
      loadWebsiteIcon(site),
    )

    expect(vaultApi.getWebsiteIcon).toHaveBeenCalledTimes(4)
    expect(maxActive).toBe(4)

    for (const site of ['alpha.example', 'beta.example', 'gamma.example', 'delta.example']) {
      inFlight.get(site)?.resolve(`data:image/png;base64,${site}`)
    }
    await vi.waitFor(() => {
      expect(vaultApi.getWebsiteIcon).toHaveBeenCalledTimes(6)
    })
    expect(maxActive).toBe(4)

    inFlight.get('epsilon.example')?.resolve('data:image/png;base64,epsilon.example')
    inFlight.get('zeta.example')?.resolve(null)

    expect(await duplicateA).toBe('data:image/png;base64,alpha.example')
    expect(await duplicateB).toBe('data:image/png;base64,alpha.example')
    expect(await Promise.all(others)).toEqual([
      'data:image/png;base64,beta.example',
      'data:image/png;base64,gamma.example',
      'data:image/png;base64,delta.example',
      'data:image/png;base64,epsilon.example',
      '',
    ])

    expect(await loadWebsiteIcon('alpha.example')).toBe('data:image/png;base64,alpha.example')
    expect(vaultApi.getWebsiteIcon).toHaveBeenCalledTimes(6)
  })

  it('cancels queued work and waits for in-flight fetches before clearing the native cache', async () => {
    const pending = new Map<string, ReturnType<typeof deferred<string | null>>>()
    vaultApi.getWebsiteIcon.mockImplementation((site) => {
      const gate = deferred<string | null>()
      pending.set(site, gate)
      return gate.promise
    })
    vaultApi.clearWebsiteIconCache.mockResolvedValue(undefined)

    const running = ['one.example', 'two.example', 'three.example', 'four.example'].map((site) => loadWebsiteIcon(site))
    const queued = loadWebsiteIcon('five.example')

    let cleared = false
    const clearing = clearCachedWebsiteIcons().then(() => {
      cleared = true
    })

    expect(await queued).toBe('')
    await Promise.resolve()
    expect(cleared).toBe(false)
    expect(vaultApi.clearWebsiteIconCache).not.toHaveBeenCalled()

    for (const gate of pending.values()) gate.resolve('data:image/png;base64,stale')
    await Promise.all(running)
    await clearing

    expect(cleared).toBe(true)
    expect(vaultApi.clearWebsiteIconCache).toHaveBeenCalledOnce()
    expect(vaultApi.getWebsiteIcon).toHaveBeenCalledTimes(4)

    vaultApi.getWebsiteIcon.mockResolvedValueOnce('data:image/png;base64,fresh')
    expect(await loadWebsiteIcon('one.example')).toBe('data:image/png;base64,fresh')
    expect(vaultApi.getWebsiteIcon).toHaveBeenCalledTimes(5)
  })
})
