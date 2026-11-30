#!/usr/bin/env node
import { readFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const index = 'https://webkitgtk.org/security.html'
const retryDelaysMs = [2000, 5000, 15000]
export const firstCheckedYear = 2020

const parseVersion = (value) => value.split('.').map((part) => Number(part))

export const compareVersions = (left, right) => {
  const a = parseVersion(left)
  const b = parseVersion(right)
  for (let position = 0; position < 3; position += 1) {
    if ((a[position] ?? 0) !== (b[position] ?? 0)) return (a[position] ?? 0) - (b[position] ?? 0)
  }
  return 0
}

export const advisoryLinks = (html, fromYear = firstCheckedYear) => [
  ...new Set(
    [...html.matchAll(/href="(\/security\/WSA-(\d{4})-\d{4}\.html)"/g)]
      .filter((match) => Number(match[2]) >= fromYear)
      .map((match) => match[1]),
  ),
]

export const fixedVersions = (html) => {
  const text = html.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ')
  return [...text.matchAll(/WebKitGTK\+?(?: and WPE WebKit)? before (\d+\.\d+\.\d+)/g)].map((match) => match[1])
}

export const shippedVersion = (bom) => {
  const versions = (bom?.components ?? [])
    .map((component) => component.purl)
    .filter((purl) => typeof purl === 'string' && purl.startsWith('pkg:generic/webkitgtk@'))
    .map((purl) => purl.slice('pkg:generic/webkitgtk@'.length))
  if (versions.length !== 1) return null
  return versions[0]
}

export const findMissingFixes = (version, advisories) =>
  advisories
    .map(({ id, fixed }) => ({ id, needed: fixed.filter((candidate) => compareVersions(candidate, version) > 0) }))
    .filter(({ needed }) => needed.length > 0)
    .map(({ id, needed }) => ({ id, needed: needed.sort(compareVersions).at(-1) }))

const fetchText = async (url, { fetchImpl = fetch, wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)) } = {}) => {
  let failure
  for (let attempt = 0; attempt <= retryDelaysMs.length; attempt += 1) {
    if (attempt > 0) await wait(retryDelaysMs[attempt - 1])
    try {
      const response = await fetchImpl(url)
      if (response.ok) return await response.text()
      failure = new Error(`${url} returned HTTP ${response.status}`)
    } catch (error) {
      failure = new Error(`${url} could not be read: ${error.message ?? error}`)
    }
  }
  throw failure
}

export const readAdvisories = async (options = {}) => {
  const links = advisoryLinks(await fetchText(index, options))
  if (links.length === 0) throw new Error(`${index} listed no advisories, so nothing was checked.`)
  const advisories = []
  for (const link of links) {
    const page = await fetchText(new URL(link, index).href, options)
    const fixed = fixedVersions(page)
    if (fixed.length === 0) throw new Error(`${link} names no fixed WebKitGTK version, so it could not be checked.`)
    advisories.push({ id: path.basename(link, '.html'), fixed })
  }
  return advisories
}

const main = async () => {
  const sbomIndex = process.argv.indexOf('--sbom')
  if (sbomIndex < 0 || !process.argv[sbomIndex + 1]) throw new Error('Usage: node tools/check-webkitgtk-advisories.mjs --sbom <appimage sbom>')
  const bom = JSON.parse(await readFile(process.argv[sbomIndex + 1], 'utf8'))
  const version = shippedVersion(bom)
  if (!version) throw new Error('The AppImage inventory names no single pinned WebKitGTK, so its advisories cannot be checked.')
  const advisories = await readAdvisories()
  const missing = findMissingFixes(version, advisories)
  if (missing.length > 0) {
    for (const { id, needed } of missing) process.stdout.write(`${id} is fixed in WebKitGTK ${needed}, newer than the bundled ${version}.\n`)
    process.exitCode = 1
    return
  }
  process.stdout.write(`The bundled WebKitGTK ${version} has every fix named in ${advisories.length} upstream advisories.\n`)
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  })
}
