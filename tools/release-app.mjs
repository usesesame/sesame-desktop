import { appendFileSync, readFileSync, readdirSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

export const desktopApps = ['native', 'tauri']
export const releasedPlatforms = ['linux', 'windows']
export const chosenAppsFile = path.join('release', 'desktop-app.json')

export const billOfMaterials = {
  native: { artifact: 'sesame-native', crate: 'sesame-lattice' },
  tauri: { artifact: 'sesame', crate: 'sesame' },
}

const bundleFolders = {
  native: path.join('src-lattice', 'target', 'bundle', 'release', 'bundle'),
  tauri: path.join('src-tauri', 'target', 'release', 'bundle'),
}
const packageFolders = { linux: ['deb', 'rpm', 'appimage'], windows: ['nsis'] }

const choicesPerPlatform = `${desktopApps.join(' or ')} for ${releasedPlatforms.join(' and ')}`

export function parseChosenApps(source) {
  let chosen
  try {
    chosen = JSON.parse(source)
  } catch {
    throw new Error(`${chosenAppsFile} is not JSON. It has to name ${choicesPerPlatform}.`)
  }
  const names = chosen && typeof chosen === 'object' && !Array.isArray(chosen) ? Object.keys(chosen).sort() : []
  if (JSON.stringify(names) !== JSON.stringify(releasedPlatforms)) {
    throw new Error(`${chosenAppsFile} has to name exactly ${releasedPlatforms.join(' and ')}.`)
  }
  for (const platform of releasedPlatforms) {
    if (!desktopApps.includes(chosen[platform])) {
      throw new Error(`${chosenAppsFile} names an unknown app for ${platform}. Use ${desktopApps.join(' or ')}.`)
    }
  }
  if (source.replaceAll('\r\n', '\n') !== `${JSON.stringify(chosen, null, 2)}\n`) {
    throw new Error(`${chosenAppsFile} repeats a system or is not formatted as two-space JSON.`)
  }
  return chosen
}

export function readChosenApps(root = path.resolve(import.meta.dirname, '..')) {
  let source
  try {
    source = readFileSync(path.join(root, chosenAppsFile), 'utf8')
  } catch {
    throw new Error(`${chosenAppsFile} cannot be read, so no app is chosen for this release.`)
  }
  return parseChosenApps(source)
}

export function chosenApp(platform, root) {
  if (!releasedPlatforms.includes(platform)) throw new Error(`No app is chosen for ${platform}.`)
  return readChosenApps(root)[platform]
}

const filesIn = (folder) => {
  try {
    return readdirSync(folder)
  } catch (error) {
    if (error.code === 'ENOENT') return []
    throw error
  }
}

export function builtPackagesOf(platform, root = path.resolve(import.meta.dirname, '..')) {
  const chosen = chosenApp(platform, root)
  for (const app of desktopApps.filter((name) => name !== chosen)) {
    for (const kind of packageFolders[platform]) {
      const folder = path.join(bundleFolders[app], kind)
      if (filesIn(path.join(root, folder)).length > 0) {
        throw new Error(`This release ships the ${chosen} app for ${platform}, but ${folder} holds packages of the ${app} app.`)
      }
    }
  }
  return path.join(root, bundleFolders[chosen])
}

export function assertSbomOfApp(sbom, app, version) {
  const { artifact, crate } = billOfMaterials[app] ?? {}
  const described = sbom?.metadata?.component
  const listed = (sbom?.components ?? []).some((component) => component?.name === crate && component.version === version)
  if (!artifact || described?.name !== artifact || described.version !== version || !listed) {
    throw new Error(`The bill of materials does not describe version ${version} of the ${app} app.`)
  }
  return sbom
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const chosen = readChosenApps()
    if (!process.env.GITHUB_OUTPUT) throw new Error('GITHUB_OUTPUT is required to pass the chosen apps on.')
    for (const platform of releasedPlatforms) {
      appendFileSync(process.env.GITHUB_OUTPUT, `${platform}=${chosen[platform]}\n`)
      process.stdout.write(`This release ships the ${chosen[platform]} app for ${platform}.\n`)
    }
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  }
}
