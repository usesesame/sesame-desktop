import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')
const IGNORED_DIRECTORIES = new Set([
  'node_modules', '.git', 'dist', 'target', 'test-results', 'release-artifacts', 'release-evidence',
])

function filesMatching(pattern, from = root) {
  const found = []
  const walk = (dir) => {
    for (const entry of readdirSync(dir)) {
      if (IGNORED_DIRECTORIES.has(entry)) continue
      const path = join(dir, entry)
      if (statSync(path).isDirectory()) walk(path)
      else if (pattern.test(entry)) found.push(path)
    }
  }
  walk(from)
  return found
}

function withoutComments(text) {
  return text
    .replace(/<#[\s\S]*?#>/g, '')
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/(^|\s)\/\/.*$/gm, '$1')
    .replace(/(^|\s)#.*$/gm, '$1')
}

test('nothing in tools/ is left behind unreferenced', () => {
  const workflowDirectory = join(root, '.github', 'workflows')
  const referrers = [
    { name: 'package.json', text: withoutComments(read('package.json')) },
    ...['vite.config.ts', 'vitest.config.ts'].map((name) => ({ name, text: withoutComments(read(name)) })),
    ...readdirSync(workflowDirectory).map((name) => ({ name, text: withoutComments(read('.github', 'workflows', name)) })),
    ...filesMatching(/\.(mjs|js|ps1)$/, join(root, 'tools')).map((path) => ({
      name: relative(join(root, 'tools'), path),
      text: withoutComments(readFileSync(path, 'utf8')),
    })),
  ]

  const orphans = []
  for (const path of readdirSync(join(root, 'tools'))) {
    if (path.endsWith('-contracts.test.mjs')) continue
    if (statSync(join(root, 'tools', path)).isDirectory()) continue
    const reachable = referrers.some((referrer) => referrer.name !== path && referrer.text.includes(path))
    if (!reachable) orphans.push(path)
  }
  assert.deepEqual(orphans, [], `these files in tools/ are referenced by nothing:\n  ${orphans.join('\n  ')}`)
})


function assertNoUpdaterPermissions(projectRoot) {
  const tauriRoot = join(projectRoot, 'src-tauri')
  const capabilities = []
  const collect = (value, source) => {
    assert.ok(value && typeof value === 'object' && !Array.isArray(value), `${source} must define a capability object`)
    assert.ok(typeof value.identifier === 'string' && value.identifier.length > 0, `${source} must define a capability identifier`)
    assert.ok(Array.isArray(value.permissions), `${source} must define a permissions array`)
    capabilities.push({ ...value, source })
  }
  for (const path of filesMatching(/\.(json|json5|toml)$/, join(tauriRoot, 'capabilities'))) {
    const source = relative(projectRoot, path).replaceAll('\\', '/')
    assert.ok(path.endsWith('.json'), `${source} must use JSON so the updater permission gate can inspect it`)
    const value = JSON.parse(readFileSync(path, 'utf8'))
    const hasCapabilities = value && !Array.isArray(value) && Object.hasOwn(value, 'capabilities')
    assert.ok(!hasCapabilities || !Object.hasOwn(value, 'identifier'), `${source} must define one capability shape`)
    const entries = Array.isArray(value) ? value : hasCapabilities ? value.capabilities : [value]
    assert.ok(Array.isArray(entries), `${source} must define a capability or a capabilities array`)
    for (const capability of entries) collect(capability, source)
  }
  for (const name of readdirSync(tauriRoot)) {
    if (!/^tauri(?:\.[^.]+)*\.conf\.(json|json5)$/.test(name) && !/^Tauri(?:\.[^.]+)*\.toml$/.test(name)) continue
    assert.ok(name.endsWith('.json'), `${name} must use JSON so the updater permission gate can inspect it`)
    const config = JSON.parse(readFileSync(join(tauriRoot, name), 'utf8'))
    const entries = config.app?.security?.capabilities ?? []
    assert.ok(Array.isArray(entries), `${name} must define a capabilities array`)
    for (const capability of entries) {
      if (typeof capability === 'string') {
        assert.ok(capability.length > 0, `${name} must reference a capability identifier`)
      } else {
        collect(capability, name)
      }
    }
  }
  const offenders = capabilities.flatMap((capability) => capability.permissions.map((permission) => {
    const identifier = typeof permission === 'string' ? permission : permission?.identifier
    assert.ok(typeof identifier === 'string' && identifier.length > 0, `${capability.source} must define a permission identifier`)
    return identifier.startsWith('updater:') ? `${capability.source} grants ${identifier}` : null
  }).filter(Boolean))
  assert.deepEqual(offenders, [], `updater permissions would hand the webview the updater plugin surface:\n  ${offenders.join('\n  ')}`)
}

test('no capability grants a webview an updater permission', () => {
  assertNoUpdaterPermissions(root)
})

test('the updater permission gate inspects inline and grouped capabilities', () => {
  const fixture = mkdtempSync(join(tmpdir(), 'sesame-updater-permissions-'))
  const tauriRoot = join(fixture, 'src-tauri')
  const capabilityRoot = join(tauriRoot, 'capabilities')
  const configPath = join(tauriRoot, 'tauri.conf.json')
  mkdirSync(capabilityRoot, { recursive: true })
  const safe = { identifier: 'fictional-safe', windows: ['main'], permissions: ['core:window:allow-show'] }
  const updater = { identifier: 'fictional-updater', windows: ['main'], permissions: ['updater:default'] }
  const configure = (capabilities) => writeFileSync(configPath, JSON.stringify({ app: { security: { capabilities } } }))
  const capabilityPath = join(capabilityRoot, 'fictional.json')
  try {
    configure([safe])
    writeFileSync(capabilityPath, JSON.stringify(safe))
    assert.doesNotThrow(() => assertNoUpdaterPermissions(fixture))
    configure([updater])
    assert.throws(() => assertNoUpdaterPermissions(fixture), /tauri.conf.json grants updater:default/)
    configure([{ ...updater, permissions: [{ identifier: 'updater:allow-download', allow: [] }] }])
    assert.throws(() => assertNoUpdaterPermissions(fixture), /tauri.conf.json grants updater:allow-download/)
    configure(['fictional-safe'])
    for (const value of [updater, [safe, updater], { capabilities: [safe, updater] }]) {
      writeFileSync(capabilityPath, JSON.stringify(value))
      assert.throws(() => assertNoUpdaterPermissions(fixture), /fictional.json grants updater:default/)
    }
    writeFileSync(capabilityPath, JSON.stringify({ ...updater, capabilities: [safe] }))
    assert.throws(() => assertNoUpdaterPermissions(fixture), /must define one capability shape/)
    writeFileSync(capabilityPath, JSON.stringify({ capabilities: null }))
    assert.throws(() => assertNoUpdaterPermissions(fixture), /must define a capability or a capabilities array/)
    writeFileSync(capabilityPath, JSON.stringify(safe))
    const platformPath = join(tauriRoot, 'tauri.windows.conf.json')
    writeFileSync(platformPath, JSON.stringify({ app: { security: { capabilities: [updater] } } }))
    assert.throws(() => assertNoUpdaterPermissions(fixture), /tauri.windows.conf.json grants updater:default/)
    rmSync(platformPath)
    for (const capability of [null, { ...safe, permissions: null }, { ...safe, permissions: [null] }]) {
      configure([capability])
      assert.throws(() => assertNoUpdaterPermissions(fixture), /must define/)
    }
    configure([safe])
    writeFileSync(capabilityPath, '{invalid')
    assert.throws(() => assertNoUpdaterPermissions(fixture), SyntaxError)
    writeFileSync(capabilityPath, JSON.stringify(safe))
    for (const name of ['fictional.toml', 'fictional.json5']) {
      const path = join(capabilityRoot, name)
      writeFileSync(path, 'fictional unsupported capability')
      assert.throws(() => assertNoUpdaterPermissions(fixture), /must use JSON/)
      rmSync(path)
    }
    for (const name of ['Tauri.toml', 'tauri.conf.json5']) {
      const path = join(tauriRoot, name)
      writeFileSync(path, 'fictional unsupported config')
      assert.throws(() => assertNoUpdaterPermissions(fixture), /must use JSON/)
      rmSync(path)
    }
  } finally {
    rmSync(fixture, { recursive: true, force: true })
  }
})

function generatedPermission(manifests, identifier) {
  const separator = identifier.lastIndexOf(':')
  if (separator > 0) {
    const scoped = manifests[identifier.slice(0, separator)]?.permissions?.[identifier.slice(separator + 1)]
    if (scoped) return scoped
  }
  return manifests['__app-acl__'].permissions[identifier] ?? null
}

function capabilityCommands(manifests, capabilities, identifier) {
  const capability = capabilities[identifier]
  assert.ok(capability, `the generated ACL does not define the ${identifier} capability`)
  const commands = new Set()
  for (const name of capability.permissions) {
    const permission = generatedPermission(manifests, name)
    assert.ok(permission, `${identifier} names permission ${name}, which the generated ACL does not define`)
    for (const command of permission.commands.allow) commands.add(command)
  }
  return commands
}


test('the quick-access window cannot reach deliberate release or input-injection commands', () => {
  const manifests = JSON.parse(read('src-tauri', 'gen', 'schemas', 'acl-manifests.json'))
  const capabilities = JSON.parse(read('src-tauri', 'gen', 'schemas', 'capabilities.json'))
  const forbidden = ['reveal_login_secret', 'auto_type', 'export_backup', 'export_vault_csv', 'export_recovery_kit', 'grant_presence', 'check_release_presence', 'release_item_field', 'set_secure_note_lock', 'copy_item_field', 'check_login_breach', 'copy_secret', 'clear_clipboard_if_unchanged', 'delete_trashed_item', 'empty_trash']

  const permission = manifests['__app-acl__'].permissions['quick-access']
  assert.ok(permission, 'the generated ACL does not define the quick-access permission')
  const granted = new Set(permission.commands.allow)
  const permissionOffenders = forbidden.filter((command) => granted.has(command))
  assert.deepEqual(
    permissionOffenders,
    [],
    `the quick-access permission grants deliberate release or input commands: ${permissionOffenders.join(', ')}`,
  )

  const reachable = capabilityCommands(manifests, capabilities, 'quick-access-capability')
  const windowOffenders = forbidden.filter((command) => reachable.has(command))
  assert.deepEqual(
    windowOffenders,
    [],
    `the quick-access window can now reach deliberate release or input commands: ${windowOffenders.join(', ')}`,
  )
})

test('only the quick-access permission hands out copy_quick_access_field', () => {
  const manifests = JSON.parse(read('src-tauri', 'gen', 'schemas', 'acl-manifests.json'))
  const capabilities = JSON.parse(read('src-tauri', 'gen', 'schemas', 'capabilities.json'))

  const holders = []
  for (const manifest of Object.values(manifests)) {
    for (const definition of Object.values(manifest.permissions ?? {})) {
      if (definition.commands.allow.includes('copy_quick_access_field')) holders.push(definition.identifier)
    }
  }
  assert.deepEqual(
    holders.sort(),
    ['quick-access'],
    `copy_quick_access_field must stay confined to the quick-access permission, but the generated ACL grants it through: ${holders.join(', ')}`,
  )
  assert.ok(
    !capabilityCommands(manifests, capabilities, 'main-capability').has('copy_quick_access_field'),
    'the main window capability gained copy_quick_access_field',
  )
})


test('no release workflow or shipping config enables the insecure loopback update path', () => {
  const workflowDirectory = join(root, '.github', 'workflows')
  const releaseWorkflows = readdirSync(workflowDirectory).filter((name) => /^release-.*\.ya?ml$/.test(name))
  assert.ok(releaseWorkflows.length >= 2, `expected the tagged-release workflows, found ${releaseWorkflows.length}`)
  const offenders = releaseWorkflows.filter((name) =>
    readFileSync(join(workflowDirectory, name), 'utf8').includes('SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK'))
  assert.deepEqual(offenders, [], `a release workflow enables the loopback-only insecure update path:\n  ${offenders.join('\n  ')}`)
  const shippingConfig = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  assert.ok(
    !shippingConfig.plugins?.updater?.dangerousInsecureTransportProtocol,
    'tauri.conf.json enables dangerousInsecureTransportProtocol',
  )
})


function runScript(step) {
  const lines = step.split('\n')
  const at = lines.findIndex((line) => /^\s*(?:- )?run:/.test(line))
  if (at < 0) return ''
  const key = lines[at].match(/^(\s*)(?:- )?run:\s*(.*)$/)
  const keyIndent = key[1].length + (lines[at].trimStart().startsWith('- ') ? 2 : 0)
  const value = key[2]
  const body = []
  for (const line of lines.slice(at + 1)) {
    if (line.trim() !== '' && line.search(/\S/) <= keyIndent) break
    body.push(line)
  }
  const style = value.match(/^([|>])(?:[+-]?[1-9]?|[1-9]?[+-]?)\s*(?:#.*)?$/)
  if (!style) {
    const plain = [value, ...body.map((line) => line.trim())].filter(Boolean).join(' ')
    const quoted = plain.match(/^(['"])([\s\S]*)\1$/)
    if (!quoted) return plain
    return quoted[1] === "'" ? quoted[2].replace(/''/g, "'") : quoted[2].replace(/\\(["\\])/g, '$1').replace(/\\n/g, '\n')
  }
  const indent = Math.min(...body.filter((line) => line.trim() !== '').map((line) => line.search(/\S/)))
  const text = body.map((line) => line.slice(indent))
  if (style[1] === '|') return text.join('\n')
  let folded = ''
  text.forEach((line, index) => {
    const previous = text[index - 1]
    if (index === 0) folded = line
    else if (line === '' || previous === '' || /^\s/.test(line) || /^\s/.test(previous)) folded += `\n${line}`
    else folded += ` ${line}`
  })
  return folded
}

const escapeOf = (shell) => (shell === 'pwsh' ? '`' : '\\')

function shellCommands(script, shell = 'bash') {
  const escape = escapeOf(shell)
  const commands = []
  let current = ''
  let quote = null
  const text = script.split(`${escape}\n`).join(' ')
  for (let index = 0; index < text.length; index += 1) {
    const character = text[index]
    if (quote) {
      if (quote === '"' && character === escape && index + 1 < text.length) {
        current += character + text[index + 1]
        index += 1
        continue
      }
      if (character === quote) quote = null
      current += character
      continue
    }
    if (character === '#' && (current === '' || /\s$/.test(current))) {
      while (index + 1 < text.length && text[index + 1] !== '\n') index += 1
      continue
    }
    if (character === "'" || character === '"') {
      quote = character
      current += character
      continue
    }
    if (character === escape && index + 1 < text.length) {
      current += /\s/.test(text[index + 1]) ? ' ' : character + text[index + 1]
      index += 1
      continue
    }
    const background = shell === 'bash' && character === '&' && !/[<>&]/.test(text[index - 1] ?? '') && !/[>&]/.test(text[index + 1] ?? '')
    if (character === '\n' || character === ';' || character === '|' || background || (character === '&' && text[index + 1] === '&')) {
      commands.push(current.trim())
      current = ''
      if (text[index + 1] === character) index += 1
      continue
    }
    current += character
  }
  commands.push(current.trim())
  return commands.filter(Boolean)
}

function shellWords(command, shell = 'bash') {
  const escape = escapeOf(shell)
  const words = []
  let word = null
  let quote = null
  for (let index = 0; index < command.length; index += 1) {
    const character = command[index]
    if (quote) {
      if (character === quote) quote = null
      else if (quote === '"' && character === escape && index + 1 < command.length) word += command[(index += 1)]
      else word += character
      continue
    }
    if (/\s/.test(character)) {
      if (word !== null) words.push(word)
      word = null
      continue
    }
    word ??= ''
    if (character === "'" || character === '"') quote = character
    else if (character === escape && index + 1 < command.length) word += command[(index += 1)]
    else word += character
  }
  if (word !== null) words.push(word)
  return words
}

const TAURI_BUILD_MENTION = /(?<![\w.@])(?:tauri|@tauri-apps\/cli(?:@[^\s'"]+)?)["']?(?:(?:\s|\\\n|`\n)+--?[\w-]*)*(?:\s|\\\n|`\n)+["']?build\b/g

const mentionCount = (text) => text.split('\n').filter((line) => !/^\s*#/.test(line)).join('\n').match(TAURI_BUILD_MENTION)?.length ?? 0

const withoutEnv = (words) => words.slice(words.findIndex((word) => !/^[A-Za-z_][A-Za-z0-9_]*=/.test(word)))

function npmScript(command) {
  const words = withoutEnv(command)
  if (words[0] !== 'npm') return null
  const separator = words.indexOf('--')
  const forwarded = separator < 0 ? [] : words.slice(separator + 1)
  const [verb, ...rest] = (separator < 0 ? words : words.slice(0, separator)).slice(1).filter((word) => !word.startsWith('-'))
  if (verb === 'test' || verb === 'start') return { name: verb, forwarded }
  return /^run(?:-script)?$/.test(verb ?? '') && rest[0] ? { name: rest[0], forwarded } : null
}

function buildWords(command) {
  const words = withoutEnv(command)
  let rest
  if (words.slice(0, 4).join(' ') === 'npm run tauri --') rest = words.slice(4)
  else if (words[0] === 'npx' && words[1] === 'tauri') rest = words.slice(2)
  else if (words[0] === 'tauri') rest = words.slice(1)
  else return null
  const at = rest.findIndex((word) => !word.startsWith('-'))
  return at >= 0 && rest[at] === 'build' ? ['npx', 'tauri', 'build', ...rest.slice(at + 1)] : null
}

const shellQuote = (word) => `'${word.replace(/'/g, `'\\''`)}'`

function scriptBuilds({ name, forwarded }, scripts, seen = new Set()) {
  if (seen.has(name) || typeof scripts[name] !== 'string') return []
  seen.add(name)
  const builds = [...scriptBuilds({ name: `pre${name}`, forwarded: [] }, scripts, seen)]
  const text = [scripts[name], ...forwarded.map(shellQuote)].join(' ')
  let read = 0
  for (const words of shellCommands(text).map((command) => shellWords(command))) {
    const build = buildWords(words)
    if (build) {
      builds.push(build)
      read += 1
    } else if (npmScript(words)) {
      builds.push(...scriptBuilds(npmScript(words), scripts, seen))
    }
  }
  if (read !== mentionCount(text)) throw new Error(`the scan cannot read the tauri build in the package script ${name}`)
  builds.push(...scriptBuilds({ name: `post${name}`, forwarded: [] }, scripts, seen))
  return builds
}

function tauriBuildInvocations(step, shell = 'bash', scripts = {}) {
  const script = runScript(step)
  if (shell === 'pwsh' && script.includes('<#')) throw new Error('the scan does not read PowerShell block comments')
  const direct = []
  const fromScripts = []
  for (const words of shellCommands(script, shell).map((command) => shellWords(command, shell))) {
    const build = buildWords(words)
    if (build) direct.push(build)
    else if (npmScript(words)) fromScripts.push(...scriptBuilds(npmScript(words), scripts))
  }
  return Object.assign(direct, { fromScripts })
}

const lockedBuild = (invocation) => {
  const words = invocation.map((word) => word.replace(/\)+$/, ''))
  const separator = words.indexOf('--')
  return separator >= 0 && words.slice(separator + 1).includes('--locked')
}

const shellIn = (block) => block.match(/^\s*shell:[ \t]*([^\n#]*?)[ \t]*(?:#.*)?$/m)?.[1]
const stepShellIn = (step) => step.match(/^(?: {6}- | {8})shell:[ \t]*([^\n#]*?)[ \t]*(?:#.*)?$/m)?.[1]

function defaultsShell(lines, indent) {
  if (lines.some((line) => new RegExp(`^ {${indent}}defaults:[ \\t]*[^\\s#]`).test(line))) throw new Error('the scan does not read flow style defaults')
  const at = lines.findIndex((line) => new RegExp(`^ {${indent}}defaults:[ \\t]*(?:#.*)?$`).test(line))
  if (at < 0) return undefined
  const block = []
  for (const line of lines.slice(at + 1)) {
    if (line.trim() !== '' && line.search(/\S/) <= indent) break
    block.push(line)
  }
  return shellIn(block.join('\n'))
}

function normalShell(shell) {
  if (/^(pwsh|powershell)$/.test(shell)) return 'pwsh'
  if (/^(bash|sh)$/.test(shell)) return 'bash'
  throw new Error(`the scan cannot read the shell ${shell}`)
}

function stepShells(step, job, workflowShell) {
  const own = stepShellIn(step) ?? defaultsShell(job.split('\n'), 4) ?? workflowShell
  const runner = job.match(/\n {4}runs-on:\s*([^\n]+)/)?.[1] ?? ''
  const shells = own !== undefined ? [own] : /windows/.test(runner) ? ['pwsh'] : /ubuntu|macos/.test(runner) ? ['bash'] : ['bash', 'pwsh']
  return shells.map(normalShell)
}

function workflowBuilds(source, scripts = {}) {
  const text = source.replace(/\r\n?/g, '\n')
  if (/uses:\s*["']?tauri-apps\/tauri-action/.test(text)) throw new Error('the scan does not read builds run by tauri-action')
  if (/(?::|^\s*-|^\s*<<:)[ \t]+[&*][^\s#]+[ \t]*(?:[|>][+-]?[ \t]*)?(?:#.*)?$/m.test(text)) throw new Error('the scan does not read YAML anchors or aliases')
  const jobsAt = text.search(/^jobs:[ \t]*(?:#.*)?$/m)
  if (jobsAt < 0) throw new Error('the workflow has no jobs block the scan can read')
  const workflowShell = defaultsShell(text.slice(0, jobsAt).split('\n'), 0)
  const jobs = []
  for (const line of text.slice(jobsAt).split('\n').slice(1)) {
    if (/^ {2}[\w-]+:[ \t]*(?:#.*)?$/.test(line)) jobs.push([line])
    else if (line.trim() === '' || /^\s*#/.test(line)) jobs.at(-1)?.push(line)
    else if (jobs.length > 0 && line.search(/\S/) > 2) jobs.at(-1).push(line)
    else throw new Error(`the scan cannot read the job line ${line}`)
  }
  const mentionsIn = mentionCount
  const mentions = mentionsIn(text)
  const builds = []
  let counted = 0
  for (const job of jobs.map((lines) => lines.join('\n'))) {
    const lines = job.split('\n')
    const stepsAt = lines.findIndex((line) => /^ {4}steps:[ \t]*(?:#.*)?$/.test(line))
    const stepLines = []
    for (const line of stepsAt < 0 ? [] : lines.slice(stepsAt + 1)) {
      if (line.trim() !== '' && !/^\s*#/.test(line) && line.search(/\S/) <= 4) break
      stepLines.push(line)
    }
    const first = stepsAt < 0 ? undefined : lines.slice(stepsAt + 1).find((line) => line.trim() !== '' && !/^\s*#/.test(line))
    if (first !== undefined && !/^ {6}- /.test(first)) throw new Error('the scan reads only steps indented by six spaces')
    for (const step of stepLines.join('\n').split(/\n(?= {6}- )/)) {
      const stepMentions = mentionsIn(step)
      if (stepMentions === 0 && !/\bnpm\b/.test(step)) continue
      counted += stepMentions
      for (const shell of stepShells(step, job, workflowShell)) {
        const invocations = tauriBuildInvocations(step, shell, scripts)
        if (invocations.length !== stepMentions) throw new Error(`a tauri build in this step was not read as a command under ${shell}`)
        for (const invocation of [...invocations, ...invocations.fromScripts]) builds.push({ shell, invocation })
      }
    }
  }
  if (counted !== mentions) throw new Error(`the scan read ${counted} of the ${mentions} tauri builds in the workflow`)
  return { builds, mentions }
}

test('the locked build check reads each tauri build on its own', () => {
  const locked = (step, shell) => tauriBuildInvocations(step, shell).length > 0 && tauriBuildInvocations(step, shell).every(lockedBuild)
  assert.equal(locked('- run: |\n    npx tauri build --bundles deb -- --locked\n    npx tauri build --bundles rpm -- --locked'), true)
  assert.equal(locked('- run: |\n    npx tauri build --bundles deb\n    npx tauri build --bundles rpm -- --locked'), false)
  assert.equal(locked('- run: |\n    npx tauri build --bundles deb -- --locked\n    npx tauri build --bundles rpm'), false)
  assert.equal(locked('- run: |\n    npx tauri build --bundles deb\n    -- --locked'), false)
  assert.equal(locked('- run: |\n    npx tauri build --bundles deb \\\n      -- --locked'), true)
  assert.equal(locked('- run: >\n    npx tauri build --bundles deb\n    --config x\n    -- --locked'), true)
  assert.equal(locked('- run: |\n    npx tauri build --bundles deb\n    xvfb-run node gate.mjs -- --locked'), false)
  assert.equal(locked("- run: npx tauri build --no-bundle; printf '%s\\n' -- --locked"), false)
  assert.equal(locked('- run: npx tauri build --no-bundle && node gate.mjs -- --locked'), false)
  assert.equal(locked('- run: npx tauri build --no-bundle | tee log -- --locked'), false)
  assert.equal(locked('- run: npx tauri build --bundles deb \\\n    -- --locked'), true)
  assert.equal(tauriBuildInvocations('- run: npx tauri build a && npx tauri build b -- --locked').length, 2)
  assert.equal(tauriBuildInvocations('- name: Build\n  run: |\n    npx tauri build a -- --locked\n- name: Next\n  run: npx tauri build b').length, 1)
  assert.equal(locked('- run: "npx tauri build --bundles deb"'), false)
  assert.equal(locked("- run: 'npx tauri build --bundles deb'"), false)
  assert.equal(locked('- run: "npx tauri build --bundles deb -- --locked"'), true)
  assert.equal(locked('- run: npx tauri build --bundles deb # -- --locked'), false)
  assert.equal(locked('- run: | # build\n    npx tauri build --bundles deb\n    -- --locked'), false)
  assert.equal(locked('- run: |2\n    npx tauri build --bundles deb\n    -- --locked'), false)
  assert.equal(locked('- run: (cd src-tauri && npx tauri build -- --locked)'), true)
  assert.equal(locked('- shell: pwsh\n  run: |\n    npx tauri build --bundles nsis `\n      -- --locked', 'pwsh'), true)
  assert.equal(locked('- run: |\n    npx tauri build --bundles nsis `\n      -- --locked', 'bash'), false)
  assert.equal(locked('- shell: pwsh\n  run: |\n    npx tauri build --bundles nsis \\\n      -- --locked', 'pwsh'), false)
  const spaced = '- run: |\n' + Array.from({ length: 7 }, (_, index) => `    npx tauri build --bundles b${index} -- --locked\n`).join('') + '    npx  tauri\tbuild --no-bundle'
  assert.equal(tauriBuildInvocations(spaced).length, 8)
  assert.equal(locked(spaced), false)
  assert.equal(locked("- run: npx tauri build --config 'configs/release -- --locked windows.json'"), false)
  assert.equal(locked('- run: npx tauri build --config "a -- --locked"'), false)
  assert.equal(locked("- run: npx tauri build --config x.json -- '--locked'"), true)
  assert.equal(locked('- run: npx tauri build --config x.json "--" "--locked"'), true)
  assert.deepEqual(stepShells('      - run: x', '  build:\n    runs-on: windows-latest\n'), ['pwsh'])
  assert.deepEqual(stepShells('      - shell: bash\n        run: x', '  build:\n    runs-on: windows-latest\n'), ['bash'])
  assert.deepEqual(stepShells('      - run: x', '  build:\n    runs-on: ubuntu-24.04\n'), ['bash'])
  assert.deepEqual(stepShells('      - run: x', '  build:\n    runs-on: ${{ matrix.os }}\n'), ['bash', 'pwsh'])
  assert.deepEqual(stepShells('      - run: x', '  build:\n    runs-on: ubuntu-24.04\n    defaults:\n      run:\n        shell: pwsh\n'), ['pwsh'])
})

test('every tauri build in a workflow refuses to change Cargo.lock', () => {
  const packageScripts = JSON.parse(read('package.json')).scripts
  const workflowDirectory = join(root, '.github', 'workflows')
  let builds = 0
  for (const name of readdirSync(workflowDirectory).filter((file) => /\.ya?ml$/.test(file))) {
    const workflow = readFileSync(join(workflowDirectory, name), 'utf8')
    for (const { shell, invocation } of workflowBuilds(workflow, packageScripts).builds) {
      builds += 1
      assert.ok(lockedBuild(invocation), `${name}: ${invocation.join(' ')} builds without --locked under ${shell}`)
    }
  }
  assert.ok(builds >= 10, `found only ${builds} tauri builds`)
})

test('the workflow scan reads every job and shell or refuses the file', () => {
  const unlocked = (text) => workflowBuilds(text).builds.some(({ invocation }) => !lockedBuild(invocation))
  const linux = (header, job) => `name: x\n${header}jobs:${job}`
  const build = '      - run: |\n          npx tauri build --bundles nsis \\\n            -- --locked\n'
  assert.equal(unlocked(linux('', '\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n' + build)), false)
  assert.equal(unlocked(linux('', ' # all jobs\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: npx tauri build --no-bundle\n')), true)
  assert.equal(unlocked('name: x\r\njobs:\r\n  build:\r\n    runs-on: ubuntu-24.04\r\n    steps:\r\n      - run: npx tauri build --no-bundle\r\n'), true)
  assert.throws(() => workflowBuilds('name: x\non: push\n'), /no jobs block/)
  assert.throws(() => workflowBuilds('name: x\njobs:\n  build:\n    runs-on: ubuntu-24.04\n  - odd\n'), /cannot read the job line/)
  assert.equal(unlocked(linux('defaults:\n  run:\n    shell: pwsh\n', '\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n' + build)), true)
  assert.equal(unlocked(linux('', '\n  build:\n    runs-on: ubuntu-24.04\n    defaults:\n      run:\n        working-directory: app\n        shell: pwsh\n    steps:\n' + build)), true)
  assert.equal(unlocked(linux('', '\n  lint:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: npm run lint\n  build: # windows\n    runs-on: windows-latest\n    steps:\n' + build)), true)
  assert.equal(unlocked(linux('', '\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: echo npx\n' + build)), false)
  assert.throws(() => workflowBuilds(linux('', '\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: echo npx tauri build -- --locked\n')), /not read as a command/)
  assert.equal(unlocked(linux('', '\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: CI=true npx tauri build --no-bundle\n')), true)
  assert.throws(() => workflowBuilds(linux('', '\n    build:\n      runs-on: ubuntu-24.04\n      steps:\n        - run: npx tauri build --no-bundle\n')), /cannot read the job line/)
  const job = (steps, runner = 'ubuntu-24.04') => linux('', `\n  build:\n    runs-on: ${runner}\n    steps:\n${steps}`)
  assert.equal(unlocked(job("      - run: >-\n          npm run tauri -- build --bundles deb\n          --config '{}'\n          -- --locked\n")), false)
  assert.equal(unlocked(job('      - run: npm run tauri -- build --bundles deb -- --config x\n')), true)
  assert.equal(unlocked(job('      - run: npm run tauri -- build --bundles deb\n')), true)
  assert.equal(unlocked(job('      - run: npx "tauri" build -- --locked\n')), false)
  assert.equal(unlocked(job('      - run: npx "tauri" build\n')), true)
  for (const other of ['npx --yes tauri build -- --locked', 'npx @tauri-apps/cli build -- --locked', 'cargo tauri build -- --locked', '& npx tauri build -- --locked']) {
    assert.throws(() => workflowBuilds(job(`      - shell: pwsh\n        run: ${other}\n`)), /not read as a command/, other)
  }
  for (const shell of ['"pwsh"', '${{ matrix.shell }}', 'cmd', 'bash -e {0}']) {
    assert.throws(() => workflowBuilds(job(`      - shell: ${shell}\n        run: npx tauri build -- --locked\n`)), /cannot read the shell/, shell)
  }
  assert.throws(() => workflowBuilds(linux('defaults: { run: { shell: pwsh } }\n', '\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n' + build)), /flow style defaults/)
  assert.throws(() => workflowBuilds(linux('', '\n  build:\n    runs-on: windows-latest\n    steps:\n    - shell: bash\n      run: echo\n    - run: npx tauri build -- --locked\n')), /six spaces/)
  assert.throws(() => workflowBuilds(linux('', '\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: &b |\n          npx tauri build \\\n            -- --locked\n  w:\n    runs-on: windows-latest\n    steps:\n      - run: *b\n')), /anchors or aliases/)
  assert.equal(unlocked(job('      - run: npx tauri build --no-bundle & echo -- --locked\n')), true)
  assert.equal(unlocked(job('      - run: npx tauri build --no-bundle 2>&1 -- --locked\n')), false)
  assert.throws(() => workflowBuilds(job('      - shell: pwsh\n        run: npx tauri build <# -- --locked #>\n')), /block comments/)
  assert.equal(unlocked(job('      - run: npm run tauri -- --verbose build --bundles deb\n')), true)
  assert.equal(unlocked(job('      - run: npm run tauri -- --verbose build --bundles deb -- --locked\n')), false)
  assert.equal(unlocked(job('      - run: npx tauri -v build --no-bundle\n')), true)
  assert.throws(() => workflowBuilds(job('      - run: npx @tauri-apps/cli@2 build -- --locked\n')), /not read as a command/)
  assert.equal(unlocked(job('      - run: |\n          npm run tauri -- \\\n            build --no-bundle\n')), true)
  const scripts = { bundle: 'npm run stage && tauri build --no-bundle', stage: 'node stage.mjs', locked: 'npm run inner', inner: 'tauri build --bundles nsis -- --locked', odd: 'cargo tauri build -- --locked' }
  assert.equal(workflowBuilds(job('      - run: npm run bundle\n'), scripts).builds.some(({ invocation }) => !lockedBuild(invocation)), true)
  assert.equal(workflowBuilds(job('      - run: npm run locked\n'), scripts).builds.every(({ invocation }) => lockedBuild(invocation)), true)
  assert.equal(workflowBuilds(job('      - run: npm run locked\n'), scripts).builds.length, 1)
  assert.throws(() => workflowBuilds(job('      - run: npm run odd\n'), scripts), /package script odd/)
  assert.throws(() => workflowBuilds(job('      - uses: tauri-apps/tauri-action@v0\n')), /tauri-action/)
  assert.equal(unlocked(linux('', '\n  build:\n    runs-on: ubuntu-24.04\n    steps:\n' + build + '    defaults:\n      run:\n        shell: pwsh\n')), true)
  assert.throws(() => workflowBuilds(linux('', '\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: &lin.build |\n          npx tauri build -- --locked\n')), /anchors or aliases/)
  assert.throws(() => workflowBuilds(job('      - shell:\n          pwsh\n        run: npx tauri build -- --locked\n')), /cannot read the shell/)
  for (const hidden of ['./node_modules/.bin/tauri build -- --locked', 'cargo-tauri build -- --locked']) {
    assert.throws(() => workflowBuilds(job(`      - run: ${hidden}\n`)), /not read as a command/, hidden)
  }
  assert.equal(unlocked(job('      - run: >\n          npx tauri\n          build --no-bundle\n')), true)
  assert.equal(unlocked(job('      - run: npx tauri\n          build --no-bundle\n')), true)
  const lifecycle = { prebundle: 'tauri build --no-bundle', bundle: 'node stage.mjs', postbundle: 'tauri build --bundles deb -- --locked' }
  assert.equal(workflowBuilds(job('      - run: npm run bundle\n'), lifecycle).builds.length, 2)
  assert.equal(workflowBuilds(job('      - run: npm run bundle\n'), lifecycle).builds.some(({ invocation }) => !lockedBuild(invocation)), true)
  assert.equal(workflowBuilds(job('      - run: npm run bundle\n'), { postbundle: 'tauri build --no-bundle', bundle: 'node stage.mjs' }).builds.some(({ invocation }) => !lockedBuild(invocation)), true)
  const forwarding = { bundle: 'tauri build --no-bundle --' }
  assert.equal(workflowBuilds(job('      - run: npm run bundle -- --locked\n'), forwarding).builds.every(({ invocation }) => lockedBuild(invocation)), true)
  assert.equal(workflowBuilds(job('      - run: npm run bundle\n'), forwarding).builds.some(({ invocation }) => !lockedBuild(invocation)), true)
  assert.equal(workflowBuilds(job("      - run: npm run bundle -- '--locked; echo'\n"), forwarding).builds.some(({ invocation }) => !lockedBuild(invocation)), true)
  for (const call of ['CI=1 npm run bundle', 'npm run -s bundle', 'npm run --silent bundle', 'npm --silent run bundle', 'npm run-script bundle', 'npm test']) {
    const withTest = { ...scripts, test: 'npm run bundle' }
    assert.equal(workflowBuilds(job(`      - run: ${call}\n`), withTest).builds.some(({ invocation }) => !lockedBuild(invocation)), true, call)
  }
  assert.equal(workflowBuilds(job('      - run: npm run envwrap\n'), { envwrap: 'FOO=1 npm run -s bundle', ...scripts }).builds.some(({ invocation }) => !lockedBuild(invocation)), true)
  assert.equal(unlocked(job("      - run: |\n          cat <<'EOF'\n          shell: pwsh\n          EOF\n          npx tauri build \\\n            -- --locked\n")), false)
})


test('the webview has no clipboard plugin authority and the clipboard stack carries no image support', () => {
  const cargo = read('src-tauri', 'Cargo.toml')
  const rust = read('src-tauri', 'src', 'lib.rs')
  const lockfile = read('src-tauri', 'Cargo.lock')

  assert.doesNotMatch(cargo, /tauri-plugin-clipboard-manager/, 'the clipboard plugin returned to the manifest')
  assert.doesNotMatch(rust, /tauri_plugin_clipboard_manager/, 'the clipboard plugin returned to the builder')
  assert.doesNotMatch(lockfile, /name = "tauri-plugin-clipboard-manager"/, 'the clipboard plugin returned to the lockfile')
  for (const capability of ['default.json', 'quick-access.json']) {
    assert.doesNotMatch(
      read('src-tauri', 'capabilities', capability),
      /clipboard-manager:/,
      `${capability} grants a clipboard plugin permission`,
    )
  }
  const arboardLines = cargo.split('\n').filter((line) => line.startsWith('arboard'))
  assert.equal(arboardLines.length, 2, 'arboard should be declared once for Linux and once for Windows')
  for (const line of arboardLines) {
    assert.match(line, /default-features = false/, `arboard regained default features: ${line}`)
  }
  assert.doesNotMatch(lockfile, /name = "image"/, 'the image decoder returned to the lockfile')
})

test('the installed-app test bridge is excluded from normal desktop builds', () => {
  const cargo = read('src-tauri', 'Cargo.toml')
  const rust = read('src-tauri', 'src', 'lib.rs')
  const frontend = read('src', 'main.ts')

  assert.match(cargo, /^wdio = \["sesame-app\/wdio", "sesame-platform\/wdio"\]$/m, 'the test-only Rust feature is missing')
  assert.match(rust, /#\[cfg\(feature = "wdio"\)\]\s*mod desktop_e2e;/)
  assert.match(
    rust,
    /#\[cfg\(feature = "wdio"\)\]\s*let builder = builder\.invoke_handler\(sesame_wdio_handler!\(\)\);/,
    'the test command is no longer confined to WDIO builds',
  )
  assert.match(
    rust,
    /#\[cfg\(not\(feature = "wdio"\)\)\]\s*let builder = builder\.invoke_handler\(sesame_handler!\(\)\);/,
    'normal builds no longer select the shipping command handler explicitly',
  )
  assert.match(frontend, /import\.meta\.env\.VITE_SESAME_WDIO === 'true'/)
  assert.match(frontend, /import\('\.\/lib\/desktop-e2e-bridge'\)/)
})


function callArgumentSlice(text, openParenIndex, singleQuotes = true) {
  let depth = 0
  let quote = null
  for (let i = openParenIndex + 1; i < text.length; i += 1) {
    const character = text[i]
    if (quote) {
      if (character === '\\') { i += 1; continue }
      if (character === quote) quote = null
      continue
    }
    if (character === '"' || (singleQuotes && character === "'")) { quote = character; continue }
    if (character === '(') depth += 1
    else if (character === ')') {
      if (depth === 0) return text.slice(openParenIndex + 1, i)
      depth -= 1
    }
  }
  return null
}

function braceBody(text, startIndex, singleQuotes = true) {
  const open = text.indexOf('{', startIndex)
  if (open < 0) return ''
  let depth = 0
  let quote = null
  for (let i = open; i < text.length; i += 1) {
    const character = text[i]
    if (quote) {
      if (character === '\\') { i += 1; continue }
      if (character === quote) quote = null
      continue
    }
    if (character === '"' || (singleQuotes && character === "'")) { quote = character; continue }
    if (character === '{') depth += 1
    else if (character === '}') {
      depth -= 1
      if (depth === 0) return text.slice(open + 1, i)
    }
  }
  return ''
}

function firstArgument(slice, singleQuotes = true) {
  let depth = 0
  let quote = null
  for (let i = 0; i < slice.length; i += 1) {
    const character = slice[i]
    if (quote) {
      if (character === '\\') { i += 1; continue }
      if (character === quote) quote = null
      continue
    }
    if (character === '"' || (singleQuotes && character === "'")) { quote = character; continue }
    if (character === '(' || character === '[' || character === '{') depth += 1
    else if (character === ')' || character === ']' || character === '}') depth -= 1
    else if (character === ',' && depth === 0) return slice.slice(0, i)
  }
  return slice
}

function stringLiterals(slice, singleQuotes = true) {
  const found = []
  const pattern = singleQuotes
    ? /"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'/g
    : /"((?:[^"\\]|\\.)*)"/g
  for (const match of slice.matchAll(pattern)) found.push(match[1] ?? match[2])
  return found
}

function callSites(text, name, singleQuotes = true) {
  const sites = []
  for (const match of text.matchAll(new RegExp(`${name}\\(`, 'g'))) {
    const slice = callArgumentSlice(text, match.index + name.length, singleQuotes)
    if (slice !== null) sites.push({ slice, index: match.index })
  }
  return sites
}

function allowlistOf(diagnostics, functionName) {
  const start = diagnostics.indexOf(`fn ${functionName}(`)
  if (start < 0) return new Set()
  return new Set(stringLiterals(braceBody(diagnostics, start, false), false))
}

function severityCodes(diagnostics) {
  const start = diagnostics.indexOf('fn severity(')
  if (start < 0) return new Set()
  const labels = new Set(['error', 'warn', 'info'])
  return new Set(stringLiterals(braceBody(diagnostics, start, false), false).filter((code) => !labels.has(code)))
}

function locationOf(text, index) {
  const before = text.slice(0, index)
  const line = before.split('\n').length
  return `${line}:${before.length - before.lastIndexOf('\n')}`
}

test('every diagnostic code the app can emit stays on the diagnostics allowlist', () => {
  const diagnostics = read('src-tauri', 'sesame-app', 'src', 'diagnostics', 'mod.rs')
  const allowedOperation = allowlistOf(diagnostics, 'allowed_operation')
  const allowedCode = allowlistOf(diagnostics, 'allowed_code')
  const allowedBrowserHost = allowlistOf(diagnostics, 'allowed_browser_host_code')
  const allowedTerminal = allowlistOf(diagnostics, 'allowed_terminal_code')
  assert.ok(allowedOperation.size && allowedCode.size && allowedBrowserHost.size && allowedTerminal.size)
  const offenders = []

  for (const path of filesMatching(/\.(ts|svelte)$/, join(root, 'src'))) {
    const text = readFileSync(path, 'utf8')
    for (const site of callSites(text, 'recordDiagnostic')) {
      const [operation, code] = stringLiterals(site.slice)
      const where = `${relative(root, path)}:${locationOf(text, site.index)}`
      if (operation && !allowedOperation.has(operation)) offenders.push(`${where} emits operation ${operation}`)
      if (code && !allowedCode.has(code)) offenders.push(`${where} emits code ${code}`)
    }
  }

  const settings = read('src', 'lib', 'controllers', 'settings-controller.ts')
  const mapping = settings.match(
    /const code = result\.code === 'hostMissing' \? '([a-z0-9_]+)'\s*\n\s*: result\.code === 'manifestMissing' \? '([a-z0-9_]+)'\s*\n\s*: result\.code === 'registrationMissing' \? '([a-z0-9_]+)' : '([a-z0-9_]+)'/
  )
  assert.ok(mapping, 'the repair-browser-integration diagnostic mapping changed shape')
  for (const code of mapping.slice(1)) {
    if (!allowedCode.has(code)) offenders.push(`settings-controller.ts dynamic mapping code ${code}`)
  }

  for (const path of [...filesMatching(/\.rs$/, join(root, 'src-tauri', 'src')), ...filesMatching(/\.rs$/, join(root, 'src-tauri', 'sesame-app', 'src')), ...filesMatching(/\.rs$/, join(root, 'src-lattice', 'src'))]) {
    const text = readFileSync(path, 'utf8')
    for (const site of callSites(text, 'record_event', false)) {
      if (/\bfn\s+$/.test(text.slice(0, site.index))) continue
      const [operation, code] = stringLiterals(site.slice, false)
      const where = relative(root, path) + ':' + locationOf(text, site.index)
      if (operation === 'browser_host') {
        if (code && !allowedBrowserHost.has(code)) offenders.push(where + ' emits code ' + code)
      } else if (operation === 'terminal' ? !allowedTerminal.has(code) : !allowedOperation.has(operation) || !allowedCode.has(code)) {
        offenders.push(where + ' emits ' + operation + ' ' + code)
      }
    }
    for (const name of ['record_browser_host_registration', 'record_browser_host_process']) {
      for (const site of callSites(text, name, false)) {
        const where = `${relative(root, path)}:${locationOf(text, site.index)}`
        for (const code of stringLiterals(site.slice, false)) {
          if (!allowedBrowserHost.has(code)) offenders.push(`${where} emits code ${code}`)
        }
      }
    }
    for (const site of callSites(text, 'record_vault_key_fallback', false)) {
      const where = `${relative(root, path)}:${locationOf(text, site.index)}`
      for (const code of stringLiterals(site.slice, false)) {
        if (!allowedCode.has(code)) offenders.push(`${where} emits code ${code}`)
      }
    }
    for (const site of callSites(text, 'RegistrationError::new', false)) {
      const code = stringLiterals(firstArgument(site.slice, false), false)[0]
      if (code && !allowedBrowserHost.has(code)) {
        offenders.push(`${relative(root, path)}:${locationOf(text, site.index)} emits code ${code}`)
      }
    }
  }

  assert.deepEqual(offenders, [], `diagnostic codes emitted outside the allowlists are rejected and never written:\n  ${offenders.join('\n  ')}`)
})


test('every allowlisted diagnostic code has an explicit severity classification', () => {
  const diagnostics = read('src-tauri', 'sesame-app', 'src', 'diagnostics', 'mod.rs')
  const allowed = new Set([
    ...allowlistOf(diagnostics, 'allowed_code'),
    ...allowlistOf(diagnostics, 'allowed_browser_host_code'),
  ])
  const classified = severityCodes(diagnostics)
  assert.ok(allowed.size && classified.size, 'diagnostic codes and severity must be present')
  const missing = [...allowed].filter((code) => !classified.has(code)).sort()
  assert.deepEqual(missing, [], `allowlisted codes with no explicit severity default to info and are pruned after a day:\n  ${missing.join('\n  ')}`)
})

test('the C ABI exports only the intended sesame_core symbols', () => {
  const rust = filesMatching(/\.rs$/, join(root, 'src-tauri')).map((path) => readFileSync(path, 'utf8'))
  const attributes = rust.flatMap((text) => text.match(/#\[no_mangle\]/g) ?? [])
  assert.equal(attributes.length, 4, 'an unexpected #[no_mangle] export was added to src-tauri')

  const exported = rust
    .flatMap((text) => [
      ...text.matchAll(/#\[no_mangle\]\s*(?:pub\s+)?(?:unsafe\s+)?extern\s+"C"\s+fn\s+([A-Za-z0-9_]+)/g),
    ].map((match) => match[1]))
    .sort()

  assert.deepEqual(exported, [
    'sesame_core_api_version',
    'sesame_core_close_vault',
    'sesame_core_entry_count',
    'sesame_core_open_vault',
  ])
})


const FEATURE_GATED_PERMISSIONS = ['desktop-e2e']

function applicationPermissions() {
  const permissions = new Map()
  const source = read('src-tauri', 'permissions', 'desktop.toml')
  const uncommented = source.split('\n').filter((line) => !line.trim().startsWith('#')).join('\n')
  for (const block of uncommented.split('[[permission]]').slice(1)) {
    const identifier = block.match(/identifier = "([a-z0-9-]+)"/)?.[1]
    const list = block.match(/commands\.allow\s*=\s*\[([\s\S]*?)\]/)?.[1] ?? ''
    assert.ok(identifier, 'an application permission has no identifier')
    const entries = list.split(',').map((entry) => entry.trim()).filter(Boolean)
    for (const entry of entries) {
      assert.match(entry, /^"[a-z0-9_]+"$/, `${identifier} lists a command this test cannot read: ${entry}`)
    }
    permissions.set(identifier, entries.map((entry) => entry.slice(1, -1)))
  }
  return permissions
}

function commandNames(block) {
  return [...block.matchAll(/(?:[a-z0-9_]+::)+([a-z0-9_]+),/g)].map((match) => match[1])
}

function shippingRegisteredCommands() {
  const lib = read('src-tauri', 'src', 'lib.rs')
  const shared = lib.match(/macro_rules! sesame_invoke_handler \{[\s\S]*?tauri::generate_handler!\[([\s\S]*?)\$\(\$extra,\)\*/)
  assert.ok(shared, 'the shared invoke handler list is no longer a single macro this test can read')
  return new Set(commandNames(shared[1]))
}

function featureRegisteredCommands() {
  const lib = read('src-tauri', 'src', 'lib.rs')
  const wdio = lib.match(/#\[cfg\(feature = "wdio"\)\]\s*macro_rules! sesame_wdio_handler \{([\s\S]*?)\n\}/)
  assert.ok(wdio, 'the wdio handler arm moved')
  return new Set(commandNames(wdio[1]))
}

function capabilityFiles() {
  const directory = join(root, 'src-tauri', 'capabilities')
  return new Map(readdirSync(directory).map((name) => {
    const capability = JSON.parse(readFileSync(join(directory, name), 'utf8'))
    return [capability.identifier, { ...capability, name }]
  }))
}

function configuredCapabilities(name) {
  return JSON.parse(read('src-tauri', name)).app.security.capabilities
}

test('every command a shipping capability permits is registered in the shipping handler', () => {
  const permissions = applicationPermissions()
  const registered = shippingRegisteredCommands()
  const capabilities = capabilityFiles()
  const shipping = configuredCapabilities('tauri.conf.json')
  assert.deepEqual(shipping, ['main-capability', 'quick-access-capability'])

  for (const identifier of shipping) {
    const capability = capabilities.get(identifier)
    assert.ok(capability, `${identifier} has no capability file`)
    for (const permission of capability.permissions) {
      assert.ok(
        !FEATURE_GATED_PERMISSIONS.includes(permission),
        `${identifier} names the feature gated ${permission} permission`,
      )
      if (!permissions.has(permission)) continue
      for (const command of permissions.get(permission)) {
        assert.ok(registered.has(command), `${identifier} permits ${command} through ${permission}, but the shipping handler does not register it`)
      }
    }
  }
})

test('each custom command belongs to exactly one application permission', () => {
  const owners = new Map()
  for (const [identifier, commands] of applicationPermissions()) {
    for (const command of commands) owners.set(command, [...(owners.get(command) ?? []), identifier])
  }
  const shared = [...owners].filter(([, identifiers]) => identifiers.length > 1).map(([command, identifiers]) => `${command} in ${identifiers.join(' and ')}`)
  assert.deepEqual(shared, [], 'a command granted by two permissions can be reached by a window that holds either one')
})

test('a permission whose commands are not all shipping commands is feature gated', () => {
  const permissions = applicationPermissions()
  const registered = shippingRegisteredCommands()
  const unregistered = [...permissions]
    .filter(([, commands]) => commands.some((command) => !registered.has(command)))
    .map(([identifier]) => identifier)
  assert.deepEqual(unregistered.sort(), [...FEATURE_GATED_PERMISSIONS].sort())
  for (const identifier of FEATURE_GATED_PERMISSIONS) {
    assert.ok(
      permissions.get(identifier).every((command) => !registered.has(command)),
      `${identifier} mixes shipping and feature gated commands`,
    )
  }
})

test('the feature gated permissions name only commands their own build registers', () => {
  const permissions = applicationPermissions()
  for (const [permission, feature] of [['desktop-e2e', 'wdio']]) {
    const registered = featureRegisteredCommands()
    assert.deepEqual(
      permissions.get(permission).filter((command) => !registered.has(command)),
      [],
      `${permission} permits a command the ${feature} build does not register`,
    )
  }
})

test('the feature gated capabilities exist only in the builds that compile their commands', () => {
  const capabilities = capabilityFiles()
  const shipped = new Set(configuredCapabilities('tauri.conf.json'))
  assert.deepEqual(capabilities.get('desktop-e2e-capability')?.permissions, ['desktop-e2e'])
  for (const identifier of ['desktop-e2e-capability']) {
    assert.ok(!shipped.has(identifier), `the shipping configuration enables ${identifier}`)
    assert.deepEqual(capabilities.get(identifier).windows, ['main'])
  }
  assert.deepEqual([...capabilities.keys()].sort(), [
    'desktop-e2e-capability',
    'main-capability',
    'quick-access-capability',
  ])
  assert.deepEqual(configuredCapabilities('tauri.wdio.conf.json'), ['main-capability', 'desktop-e2e-capability'])
  const wdioCommands = [
    ...read('.github', 'workflows', 'ci.yml').matchAll(/tauri build --features wdio[^\n]*/g),
    ...read('.github', 'workflows', 'release-early-access.yml').matchAll(/tauri build --features wdio[^\n]*/g),
    ...read('.github', 'workflows', 'release-linux-early-access.yml').matchAll(/tauri build --features wdio[^\n]*/g),
  ]
  assert.ok(wdioCommands.length >= 3)
  for (const command of wdioCommands) assert.match(command[0], /--config src-tauri\/tauri\.wdio\.conf\.json/)
})

test('the generated capability manifest matches the capability files', () => {
  const generated = JSON.parse(read('src-tauri', 'gen', 'schemas', 'capabilities.json'))
  const capabilities = capabilityFiles()
  for (const [identifier, capability] of Object.entries(generated)) {
    assert.deepEqual(capability.permissions, capabilities.get(identifier)?.permissions, `${identifier} drifted from its capability file`)
  }
  assert.ok(generated['main-capability'] && generated['quick-access-capability'])
})

test('the generated ACL grants the feature gated commands only to their own builds', () => {
  const manifests = JSON.parse(read('src-tauri', 'gen', 'schemas', 'acl-manifests.json'))
  const capabilities = Object.fromEntries(capabilityFiles())
  const permissions = applicationPermissions()
  const enabledCommands = (configName) => {
    const commands = new Set()
    for (const identifier of configuredCapabilities(configName)) {
      for (const command of capabilityCommands(manifests, capabilities, identifier)) commands.add(command)
    }
    return commands
  }

  const release = enabledCommands('tauri.conf.json')
  for (const [permission, configName, capabilityName] of [
    ['desktop-e2e', 'tauri.wdio.conf.json', 'desktop-e2e-capability'],
  ]) {
    const granted = [...capabilityCommands(manifests, capabilities, capabilityName)].sort()
    assert.deepEqual(granted, [...permissions.get(permission)].sort(), `${capabilityName} drifted from the ${permission} permission`)
    const feature = enabledCommands(configName)
    for (const command of granted) {
      assert.ok(feature.has(command), `${configName} cannot reach ${command} through ${capabilityName}`)
      assert.ok(!release.has(command), `the release build reaches ${command} through ${capabilityName}`)
    }
  }
})

test('the generated ACL grants Sync only to the main window', () => {
  const manifests = JSON.parse(read('src-tauri', 'gen', 'schemas', 'acl-manifests.json'))
  const capabilities = Object.fromEntries(capabilityFiles())
  const permissions = applicationPermissions()
  const main = capabilityCommands(manifests, capabilities, 'main-capability')
  const quickAccess = capabilityCommands(manifests, capabilities, 'quick-access-capability')
  const sync = permissions.get('sync')
  assert.ok(sync?.length > 0)
  assert.deepEqual(manifests['__app-acl__'].permissions.sync.commands.allow.slice().sort(), sync.slice().sort())
  for (const command of sync) {
    assert.ok(main.has(command), `the main window cannot reach ${command}`)
    assert.ok(!quickAccess.has(command), `the quick access window can reach ${command}`)
  }
})

test('no webview holds a clipboard plugin permission or the clipboard plugin client', () => {
  const capabilities = capabilityFiles()
  for (const capability of capabilities.values()) {
    assert.ok(
      !capability.permissions.some((permission) => String(permission).startsWith('clipboard-manager:')),
      `${capability.identifier} grants a clipboard plugin permission`,
    )
  }
  const packageJson = JSON.parse(read('package.json'))
  assert.ok(!packageJson.dependencies['@tauri-apps/plugin-clipboard-manager'], 'the renderer regained the clipboard plugin client')
  assert.ok(!JSON.parse(read('package-lock.json')).packages['node_modules/@tauri-apps/plugin-clipboard-manager'])
  for (const path of filesMatching(/\.(ts|svelte)$/, join(root, 'src'))) {
    assert.doesNotMatch(readFileSync(path, 'utf8'), /@tauri-apps\/plugin-clipboard-manager/, `${relative(root, path)} imports the clipboard plugin`)
  }
  const arboardCopy = read('src-tauri', 'src', 'adapters', 'platform', 'clipboard.rs')
  assert.doesNotMatch(arboardCopy, /tauri_plugin_clipboard_manager/)
})

function parseContentSecurityPolicy(policy) {
  const directives = new Map()
  for (const part of policy.split(';').map((entry) => entry.trim()).filter(Boolean)) {
    const [name, ...sources] = part.split(/\s+/)
    assert.ok(!directives.has(name), `the policy repeats ${name}`)
    directives.set(name, sources)
  }
  return directives
}

test('the content security policy closes every embedding and worker route', () => {
  const security = JSON.parse(read('src-tauri', 'tauri.conf.json')).app.security
  const production = parseContentSecurityPolicy(security.csp)
  const development = parseContentSecurityPolicy(security.devCsp)
  const wdio = parseContentSecurityPolicy(JSON.parse(read('src-tauri', 'tauri.wdio.conf.json')).app.security.csp)
  const closed = ['frame-src', 'worker-src', 'media-src', 'manifest-src', 'frame-ancestors', 'object-src']
  for (const policy of [production, development, wdio]) {
    for (const directive of closed) assert.deepEqual(policy.get(directive), ["'none'"], `${directive} is not 'none'`)
    assert.deepEqual(policy.get('default-src'), ["'self'"])
    assert.deepEqual(policy.get('base-uri'), ["'self'"])
    assert.deepEqual(policy.get('form-action'), ["'self'"])
  }
  assert.deepEqual(production.get('script-src'), ["'self'"])
  assert.deepEqual(production.get('connect-src'), ["'self'", 'ipc:', 'http://ipc.localhost'])
  assert.deepEqual(production.get('img-src'), ["'self'", 'data:'])
  assert.deepEqual(development.get('img-src'), ["'self'", 'data:'])
  assert.deepEqual(wdio.get('img-src'), ["'self'", 'data:'])
  assert.deepEqual(wdio.get('script-src'), ["'self'"])
  assert.deepEqual(wdio.get('connect-src'), ["'self'", 'ipc:', 'http://ipc.localhost', 'http://127.0.0.1:*'])
  assert.deepEqual(development.get('script-src'), ["'self'", "'unsafe-inline'", "'unsafe-eval'"])
  assert.deepEqual(development.get('connect-src'), ["'self'", 'ipc:', 'http://ipc.localhost', 'http://localhost:5173', 'ws://localhost:5173'])
})

test('the prototype stays frozen in every webview configuration', () => {
  for (const name of ['tauri.conf.json', 'tauri.wdio.conf.json']) {
    const config = JSON.parse(read('src-tauri', name))
    assert.equal(config.app.security.freezePrototype, true, `${name} leaves the prototype writable`)
  }
})


test('the shipping style policy has no inline allowance', () => {
  const security = JSON.parse(read('src-tauri', 'tauri.conf.json')).app.security
  const production = parseContentSecurityPolicy(security.csp)
  const wdio = parseContentSecurityPolicy(JSON.parse(read('src-tauri', 'tauri.wdio.conf.json')).app.security.csp)
  assert.deepEqual(production.get('style-src'), ["'self'"])
  assert.deepEqual(wdio.get('style-src'), ["'self'"])
  assert.ok(!production.has('style-src-attr') && !production.has('style-src-elem'))
  for (const policy of [production, wdio]) {
    for (const [directive, sources] of policy) {
      assert.ok(!sources.includes("'unsafe-inline'") && !sources.includes("'unsafe-eval'"), `${directive} allows inline or eval`)
    }
  }
  const html = [read('index.html'), read('quick-access.html')].join('\n')
  assert.doesNotMatch(html, /<style[\s>]|\sstyle\s*=/, 'an entry page carries inline style the policy now blocks')
})


test('the Activity record is reachable only from the main window', () => {
  const permissions = applicationPermissions()
  const recordCommands = permissions.get('release-record')
  assert.ok(recordCommands, 'the release-record permission is missing')
  assert.ok(recordCommands.length > 0, 'the release-record permission names no command')
  for (const command of recordCommands) assert.match(command, /release_record/, `${command} is not a record command`)
  for (const [identifier, commands] of permissions) {
    if (identifier === 'release-record') continue
    const leaked = commands.filter((command) => command.includes('release_record'))
    assert.deepEqual(leaked, [], `${identifier} also grants a record command`)
  }
  const holders = [...capabilityFiles()]
    .filter(([, capability]) => capability.permissions.includes('release-record'))
    .map(([identifier, capability]) => [identifier, capability.windows])
  assert.deepEqual(holders, [['main-capability', ['main']]])
  const emit = read('src-tauri', 'src', 'commands', 'release_record.rs')
  assert.match(emit, /emit_to\("main", RELEASE_RECORD_CHANGED/, 'the record status is not sent to the main window only')
  assert.doesNotMatch(emit, /\.emit\(/, 'the record status is broadcast to every window')
})


test('the shared Sync fixtures name a server commit and match their recorded hashes', () => {
  const directory = ['src-tauri', 'contracts', 'sync', 'v3']
  const source = JSON.parse(read(...directory, 'source.json'))
  assert.equal(source.sourceRepository, 'usesesame/sesame-server')
  assert.match(source.sourceCommit, /^[0-9a-f]{40}$/)
  assert.deepEqual(Object.keys(source.files).sort(), ['v3-fixture.json', 'wire-fixture.json'])
  for (const [file, digest] of Object.entries(source.files)) {
    assert.equal(createHash('sha256').update(readFileSync(join(root, ...directory, file))).digest('hex'), digest)
    assert.equal(source.sourcePaths[file], `internal/${file === 'v3-fixture.json' ? 'syncproto' : 'syncv3http'}/testdata/${file}`)
  }
})

test('each desktop webview gets only its pinned least-privilege Tauri permissions', () => {
  const main = JSON.parse(read('src-tauri', 'capabilities', 'default.json'))
  const quickAccess = JSON.parse(read('src-tauri', 'capabilities', 'quick-access.json'))

  assert.deepEqual(main.windows, ['main'])
  assert.deepEqual(main.permissions, [
    'core:app:allow-version',
    'core:event:allow-listen',
    'core:event:allow-unlisten',
    'core:window:allow-close',
    'core:window:allow-minimize',
    'core:window:allow-start-dragging',
    'core:window:allow-toggle-maximize',
    'core:webview:deny-internal-toggle-devtools',
    'vault-lifecycle',
    'vault-read',
    'vault-edit',
    'vault-tools',
    'backup-import',
    'account-service',
    'desktop-updater',
    'diagnostics',
    'external-navigation',
    'browser-approval',
    'terminal-approval',
    'release-record',
    'desktop-settings',
    'website-icons',
    'clipboard-guard',
    'sync',
  ])

  assert.deepEqual(quickAccess.windows, ['quick-access'])
  assert.deepEqual(quickAccess.permissions, [
    'core:event:allow-listen',
    'core:event:allow-unlisten',
    'core:window:allow-hide',
    'core:webview:deny-internal-toggle-devtools',
    'quick-access',
  ])

  for (const capability of capabilityFiles().values()) {
    for (const permission of capability.permissions) {
      const id = typeof permission === 'string' ? permission : permission?.identifier
      assert.ok(typeof id === 'string' && id.length > 0, `${capability.identifier} must define a permission identifier`)
      assert.ok(id !== 'core:default', `${capability.identifier} must not grant core:default`)
      assert.ok(!id.startsWith('opener:'), `${capability.identifier} must not grant ${id}`)
      assert.ok(!id.startsWith('dialog:'), `${capability.identifier} must not grant ${id}`)
    }
  }

  for (const capability of [main, quickAccess]) {
    assert.ok(
      capability.permissions.includes('core:webview:deny-internal-toggle-devtools'),
      `${capability.identifier} must deny internal devtools toggling`,
    )
  }

  const pkg = JSON.parse(read('package.json'))
  for (const forbidden of ['@tauri-apps/plugin-opener', '@tauri-apps/plugin-dialog']) {
    assert.ok(
      !pkg.dependencies?.[forbidden] && !pkg.devDependencies?.[forbidden] && !pkg.optionalDependencies?.[forbidden],
      `package.json must not depend on ${forbidden}`,
    )
  }

  const buildRs = withoutComments(read('src-tauri', 'build.rs'))
  assert.match(buildRs, /app_manifest\(tauri_build::AppManifest::new\(\)\)/)
})

test('every configured window is created in code, turns off WebView2 autofill, and pins the JIT-disabled browser arguments', () => {
  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  const windows = config.app.windows
  assert.deepEqual(windows.map((window) => window.label).sort(), ['main', 'quick-access'])
  const wryDefaults = '--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required'
  const expectedArgs = `${wryDefaults} --js-flags=--jitless`
  for (const window of windows) {
    assert.strictEqual(window.create, false, `window ${window.label} must be created in code`)
    assert.strictEqual(window.generalAutofillEnabled, false, `window ${window.label} must turn general autofill off`)
    assert.equal(window.additionalBrowserArgs, expectedArgs, `window ${window.label} must use the shared browser arguments`)
  }
  assert.equal(config.bundle.windows.minimumWebview2Version, '91.0.864.35')
  const shell = withoutComments(read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs'))
  const mainBuilder = braceBody(shell, shell.indexOf('fn ensure_main_window('), false)
  assert.match(mainBuilder, /\.additional_browser_args\(WEBVIEW2_BROWSER_ARGUMENTS\)/)
  assert.match(mainBuilder, /\.general_autofill_enabled\(false\)/)
  assert.doesNotMatch(shell, /\.general_autofill_enabled\(true\)/)
  const lock = read('src-tauri', 'Cargo.lock')
  const wry = lock.match(/\[\[package\]\]\nname = "wry"\nversion = "([^"]+)"/)
  assert.ok(wry, 'Cargo.lock must lock wry')
  assert.equal(wry[1], '0.58.2', 'update the wry defaults before changing wry')
})

test('the desktop app claims the profile before it touches anything in it', () => {
  const lib = withoutComments(read('src-tauri', 'src', 'lib.rs'))
  const setup = braceBody(lib, lib.indexOf('.setup(|app| {'), false)
  assert.match(setup, /^\s*\{?\s*if !adapters::platform::profile_access::claim\(app\) \{\s*return Ok\(\(\)\);\s*\}/)
})

test('a Windows step that runs several commands stops at the first failure', () => {
  const jobs = read('.github', 'workflows', 'ci.yml').split(/^(?= {2}[\w-]+:$)/m)
  const windows = jobs.filter((job) => /^ {4}runs-on: windows-/m.test(job))
  assert.ok(windows.length > 0)
  for (const job of windows) {
    for (const step of job.split(/^(?= {6}- )/m)) {
      const script = step.match(/^ {8}run: [|>][+-]?\n([\s\S]*)/m)?.[1] ?? ''
      const commands = script.match(/^ {10}(?:cargo|node|npm|npx) /gm) ?? []
      if (commands.length > 1) assert.match(step, /^ {8}shell: bash$/m, step.split('\n', 1)[0])
    }
  }
})

const PLAIN_RETURN = /fn (\w+)(?:<[^>]*>)?\([^{]*?\) -> [^{]*?(?<!&)(?<!&mut )\[u8; (?:32|\w*KEY_BYTES|SHARED_SECRET_BYTES)\]/g
const PLAIN_VALUE = /\b(\w+): (?:[\w:]+<)*\[u8; (?:32|\w*KEY_BYTES(?: as usize)?|SHARED_SECRET_BYTES)\]/g
const PLAIN_LOCAL = /let (?:mut )?(\w*key) = (?:(?:\w+::)*Zeroizing::new\()?\[0/g
const NOT_VAULT_KEYS = {
  'sesame-core/src/vault_key.rs': ['bytes'],
  'sesame-core/src/release_record.rs': ['line_hash', 'prev'],
  'sesame-app/src/network/freshness.rs': ['key_bytes'],
  'sesame-app/src/application/updater.rs': ['public_key_array'],
  'sesame-app/src/application/browser_pairing/store.rs': ['secret'],
  'sesame-sync/src/xwing.rs': ['ml_kem_public', 'ml_kem_secret_bytes', 'public_key', 'x25519_ciphertext', 'x25519_public'],
  'sesame-sync/src/keys.rs': ['bytes', 'classical', 'ephemeral_array', 'public_key', 'secret_bytes'],
  'sesame-sync/src/floor.rs': ['key_bytes'],
  'sesame-sync/src/devicelist.rs': ['public_key'],
  'sesame-sync/src/identity.rs': ['encryption_array', 'encryption_secret', 'signing_public_key'],
}

function plainArrays(text) {
  const shipped = text.split(/#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))? )?mod \w+ \{/)[0]
    .replace(/#\[cfg\(test\)\]\s*pub fn [^{]*\{/g, '')
  return [...new Set([PLAIN_RETURN, PLAIN_VALUE, PLAIN_LOCAL]
    .flatMap((pattern) => [...shipped.matchAll(pattern)].map((match) => match[1])))].sort()
}

test('vault keys travel in the wiped key type and never as plain arrays', () => {
  for (const [name, source] of [
    ['key', 'pub fn new(mut key: [u8; 32]) -> VaultResult<Self> {'],
    ['key', 'pub fn new(mut key: [u8; KEY_BYTES]) -> VaultResult<Self> {'],
    ['key_array', 'fn adopt(session: &mut UnlockedVault, mut key_array: [u8; 32]) -> VaultResult<()> {'],
    ['vault_key', 'struct Held { vault_key: Zeroizing<[u8; 32]>, }'],
    ['key', 'pub struct AdoptionWraps { key: zeroize::Zeroizing<[u8; 32]>, }'],
    ['key', 'pub fn new(mut key: [u8; KEY_BYTES as usize]) -> VaultResult<Self> {'],
    ['new_key', 'let mut new_key = zeroize::Zeroizing::new([0u8; 32]);'],
    ['derive_key', 'fn derive_key(vault_key: &[u8; 32], salt: &[u8; 16]) -> VaultResult<Zeroizing<[u8; 32]>> {'],
    ['open_and_unwrap', 'pub fn open_and_unwrap(key_name: &str, ciphertext: &[u8]) -> VaultResult<[u8; 32]> {'],
    ['take', 'pub fn take(&mut self, now: u64) -> Option<([u8; 32], DeviceListEntry)> {'],
    ['derive', 'fn derive(shared: &mut [u8; 32], nonce: &[u8]) -> VaultResult<([u8; 32], Vec<u8>)> {'],
    ['wrapping_key', 'let mut wrapping_key = [0u8; 32];'],
  ]) assert.deepEqual(plainArrays(source), [name], source)
  assert.deepEqual(plainArrays('pub fn new(key: &[u8; 32]) -> VaultResult<KeyBytes> {'), [])

  const found = Object.fromEntries(['sesame-core', 'sesame-app', 'sesame-sync'].flatMap((crate) =>
    filesMatching(/\.rs$/, join(root, 'src-tauri', crate, 'src'))
      .filter((path) => !/tests?(?:_support)?\.rs$/.test(path))
      .map((path) => [relative(join(root, 'src-tauri'), path).replaceAll('\\', '/'), plainArrays(readFileSync(path, 'utf8'))])
      .filter(([, names]) => names.length > 0)))
  assert.deepEqual(found, NOT_VAULT_KEYS)
})

test('every Sync command that changes the key or saved state waits for a running sync', () => {
  const transfer = withoutComments(read('src-tauri', 'src', 'commands', 'sync_transfer.rs'))
  const settings = withoutComments(read('src-tauri', 'src', 'commands', 'sync.rs'))
  const claimed = (source, name, before) => {
    const body = braceBody(source, source.indexOf(`fn ${name}(`), false)
    const claim = body.search(/let _?run = (?:super::sync_transfer::)?claim\(&coordinator\)\?;/)
    return claim >= 0 && claim < body.indexOf(before)
  }
  for (const name of [
    'sync_upload_vault', 'sync_download_vault', 'sync_take_new_key', 'sync_remove_device',
    'sync_rotate_vault_key', 'sync_upgrade_device_key', 'sync_resolve_conflict',
  ]) assert.ok(claimed(transfer, name, '.await'), name)
  assert.ok(claimed(settings, 'sync_disable', 'leave_vault('), 'sync_disable')
})
