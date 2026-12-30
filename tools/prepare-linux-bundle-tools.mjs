import { createHash } from 'node:crypto'
import { chmod, mkdir, readFile, rename, writeFile } from 'node:fs/promises'
import path from 'node:path'

export const pinnedBundleTools = {
  x86_64: [
    {
      directory: 'linuxdeploy-plugin-appimage-x86_64',
      name: 'linuxdeploy-plugin-appimage.AppImage',
      url: 'https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage',
      sha256: '992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3',
    },
  ],
}

export function toolPins(architecture) {
  const pins = pinnedBundleTools[architecture]
  if (!pins) throw new Error(`No pinned Linux bundling tools for ${architecture}.`)
  return pins
}

export function digest(bytes) {
  return createHash('sha256').update(bytes).digest('hex')
}

export const downloadRetryDelaysMs = [2000, 5000, 15000]

function retryableStatus(status) {
  return status === 408 || status === 429 || status >= 500
}

export async function fetchTool(tool, { fetchImpl = fetch, delaysMs = downloadRetryDelaysMs, wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)) } = {}) {
  let failure
  for (let attempt = 0; attempt <= delaysMs.length; attempt += 1) {
    if (attempt > 0) await wait(delaysMs[attempt - 1])
    let response
    try {
      response = await fetchImpl(tool.url, { redirect: 'follow' })
      if (response.ok) return Buffer.from(await response.arrayBuffer())
    } catch (error) {
      failure = new Error(`Could not download ${tool.name}: ${error.message ?? error}.`)
      continue
    }
    failure = new Error(`Could not download ${tool.name}: HTTP ${response.status}.`)
    if (!retryableStatus(response.status)) throw failure
  }
  throw failure
}

export async function installPinnedTool(tool, toolsDir) {
  const target = path.join(toolsDir, tool.directory ?? '', tool.name)
  const existing = await readFile(target).catch(() => null)
  if (existing && digest(existing) === tool.sha256) return { name: tool.name, path: target, downloaded: false }
  const bytes = await fetchTool(tool)
  const actual = digest(bytes)
  if (actual !== tool.sha256) {
    throw new Error(`${tool.name} does not match its pinned SHA-256: expected ${tool.sha256}, received ${actual}.`)
  }
  const temporary = `${target}.download`
  await mkdir(path.dirname(target), { recursive: true })
  await writeFile(temporary, bytes)
  await chmod(temporary, 0o755)
  await rename(temporary, target)
  return { name: tool.name, path: target, downloaded: true, bytes: bytes.length }
}
