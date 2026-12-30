import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync, readdirSync, statSync } from 'node:fs'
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


test('no release workflow enables the insecure loopback update path', () => {
  const workflowDirectory = join(root, '.github', 'workflows')
  const releaseWorkflows = readdirSync(workflowDirectory).filter((name) => /^release-.*\.ya?ml$/.test(name))
  assert.ok(releaseWorkflows.length >= 2, `expected the tagged-release workflows, found ${releaseWorkflows.length}`)
  const offenders = releaseWorkflows.filter((name) =>
    readFileSync(join(workflowDirectory, name), 'utf8').includes('SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK'))
  assert.deepEqual(offenders, [], `a release workflow enables the loopback-only insecure update path:\n  ${offenders.join('\n  ')}`)
})


test('every Cargo command in a workflow, a script or a package build refuses to change Cargo.lock', () => {
  const workflowDirectory = join(root, '.github', 'workflows')
  const commands = [
    ...Object.entries(JSON.parse(read('package.json')).scripts).flatMap(([name, script]) => script.split('&&').map((text) => [name, text])),
    ...readdirSync(workflowDirectory).flatMap((name) => read('.github', 'workflows', name).replace(/\\\n\s*/g, '').split('\n').map((text) => [name, text])),
    ...['bundle-native-desktop.mjs', 'package-native-desktop.mjs'].flatMap((name) => read('tools', name).split('\n').map((text) => [name, text])),
  ].filter(([, text]) => /\bcargo(?:',? \[?'| )(?:build|test|run|clippy|bench)\b/.test(text))
  for (const name of ['desktop:test:rust', 'ci.yml', 'bundle-native-desktop.mjs', 'package-native-desktop.mjs']) {
    assert.ok(commands.some(([source]) => source === name), `${name} runs no Cargo command`)
  }
  for (const [name, text] of commands) assert.match(text, /--locked/, `${name}: ${text.trim()}`)
})

test('neither dependency graph carries an image decoder for the clipboard', () => {
  for (const workspace of ['src-tauri', 'src-lattice']) {
    assert.doesNotMatch(read(workspace, 'Cargo.lock'), /^name = "image"$/m, workspace)
  }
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

  for (const path of [...filesMatching(/\.rs$/, join(root, 'src-tauri', 'sesame-app', 'src')), ...filesMatching(/\.rs$/, join(root, 'src-lattice', 'src'))]) {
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

test('every Sync action that changes the key or saved state waits for a running sync', () => {
  const syncing = withoutComments(read('src-lattice', 'src', 'syncing.rs'))
  const guarded = syncing.slice(syncing.indexOf('let _manual ='))
  assert.match(guarded, /^let _manual = self\s*\.coordinator\s*\.begin_manual\(\)\s*\.ok_or_else\([^\n]*\)\?;\s*match action \{/)
  const administered = guarded.slice(0, guarded.indexOf('self.administer_sync('))
  for (const action of ['UpgradeKey', 'TakeKey', 'RemoveDevice(_)', 'RotateKey', 'ResetRemote', 'TurnOff']) {
    assert.ok(administered.includes(action), action)
  }
  assert.match(guarded, /\n +Resolve if /)
  assert.equal(syncing.match(/self\.administer_sync\(/g).length, 1)
})
