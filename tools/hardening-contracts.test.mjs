import assert from 'node:assert/strict'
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

test('shipping webviews do not expose embedded Edge inspection surfaces', () => {
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const rust = read('src-tauri', 'src', 'lib.rs')
  const capability = read('src-tauri', 'capabilities', 'default.json')
  const main = read('src', 'main.ts')
  const quickAccess = read('src', 'quick-access-main.ts')

  assert.match(shell, /cfg\(all\(windows, not\(debug_assertions\)\)\)/)
  assert.match(shell, /SetAreDefaultContextMenusEnabled\(false\)/)
  assert.match(shell, /SetAreDevToolsEnabled\(false\)/)
  assert.match(rust, /cfg\(all\(windows, not\(debug_assertions\)\)\)/)
  for (const variable of [
    'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS',
    'WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER',
    'WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER',
  ]) {
    assert.match(rust, new RegExp(`"${variable}"`))
  }
  const run = rust.indexOf('pub fn run()')
  const preparation = rust.indexOf('prepare_release_webview_environment();', run)
  const builder = rust.indexOf('tauri::Builder::default()', run)
  assert.ok(run >= 0 && preparation > run && builder > preparation)
  assert.match(capability, /core:webview:deny-internal-toggle-devtools/)
  for (const entrypoint of [main, quickAccess]) {
    assert.match(entrypoint, /import\.meta\.env\.PROD/)
    assert.match(entrypoint, /disableDefaultContextMenu\(\)/)
  }
})

test('release Linux builds scrub WebKit inspection variables before the Tauri builder starts', () => {
  const rust = read('src-tauri', 'src', 'lib.rs')
  const module = read('src-tauri', 'src', 'adapters', 'platform', 'webview_environment.rs')
  const platform = read('src-tauri', 'src', 'adapters', 'platform', 'mod.rs').replace(/\s+/g, '').replace(/,\)/g, ')')

  const release = /#\[cfg\(all\(target_os = "linux", not\(debug_assertions\), not\(feature = "wdio"\)\)\)\]\s*fn prepare_release_webview_environment\(\) \{\s*adapters::platform::webview_environment::remove_inspection_variables\(\);/
  assert.match(rust, release, 'the Linux release preparation does not call the scrub')
  assert.match(platform, /cfg\(any\(test,all\(target_os="linux",not\(debug_assertions\),not\(feature="wdio"\)\)\)\)\]pub\(crate\)modwebview_environment;/)
  for (const variable of [
    'TAURI_WEBVIEW_AUTOMATION',
    'WEBKIT_INSPECTOR_SERVER',
    'WEBKIT_INSPECTOR_HTTP_SERVER',
    'WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS',
    'WEBKIT_ENABLE_DEBUG_PERMISSIONS_IN_SANDBOX',
    'WEBKIT_INJECTED_BUNDLE_PATH',
    'SSL_CERT_FILE',
    'SSL_CERT_DIR',
  ]) {
    assert.match(module, new RegExp(`"${variable}"`), `${variable} is not scrubbed`)
  }
  assert.match(module, /BLOCKED_PREFIXES[^=]*=\s*\["JSC_"\]/)
  for (const workaround of ['WEBKIT_DISABLE_DMABUF_RENDERER', 'WEBKIT_DISABLE_COMPOSITING_MODE']) {
    assert.doesNotMatch(
      module.slice(0, module.indexOf('#[cfg(test)]')),
      new RegExp(workaround),
      `${workaround} is a rendering workaround and must stay available`,
    )
  }
  const run = rust.indexOf('pub fn run()')
  const preparation = rust.indexOf('prepare_release_webview_environment();', run)
  const builder = rust.indexOf('tauri::Builder::default()', run)
  assert.ok(run >= 0 && preparation > run && builder > preparation)
})

const LINUX_WEBKIT_SETTINGS = [
  'set_enable_webgl',
  'set_enable_webaudio',
  'set_enable_media',
  'set_enable_mediasource',
  'set_enable_encrypted_media',
  'set_enable_media_stream',
  'set_enable_webrtc',
  'set_enable_page_cache',
  'set_enable_dns_prefetching',
  'set_enable_developer_extras',
  'set_allow_file_access_from_file_urls',
  'set_allow_universal_access_from_file_urls',
  'set_javascript_can_open_windows_automatically',
  'set_javascript_can_access_clipboard',
]

function linuxWebviewHardening() {
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const attribute = '#[cfg(target_os = "linux")]\nfn harden_release_webview'
  const start = shell.indexOf(attribute)
  assert.ok(start >= 0, 'the Linux webview hardening function is missing')
  assert.equal(
    shell.slice(start, shell.indexOf('fn harden_release_webview', start)).trim(),
    '#[cfg(target_os = "linux")]',
    'the Linux webview hardening does not apply to debug builds',
  )
  return braceBody(shell, start)
}

test('the Linux webview turns off every WebKit engine feature the app never uses', () => {
  const cargo = read('src-tauri', 'Cargo.toml')
  const linuxDependencies = cargo.slice(
    cargo.indexOf(`[target.'cfg(target_os = "linux")'.dependencies]`),
    cargo.indexOf(`[target.'cfg(target_os = "linux")'.dev-dependencies]`),
  )
  assert.match(
    linuxDependencies,
    /^webkit2gtk = \{ version = "=2\.0\.2", features = \["v2_20"\] \}$/m,
    'webkit2gtk is not pinned to the locked crate under the Linux target',
  )

  const hardening = linuxWebviewHardening()
  assert.match(hardening, /window\.with_webview\(/, 'the Linux hardening does not run on the platform WebView')
  assert.match(hardening, /platform\.inner\(\)/, 'the Linux hardening does not use the platform WebView')
  for (const setting of LINUX_WEBKIT_SETTINGS) {
    assert.match(hardening, new RegExp(`${setting}\\(false\\)`), `${setting} is not turned off`)
  }
  assert.match(
    hardening,
    /connect_permission_request\(\|_, request\| \{\s*request\.deny\(\);\s*true\s*\}\)/,
    'the Linux webview no longer denies permission requests',
  )
})

test('an unexpected web process exit locks the vault and reloads at most twice', () => {
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const diagnostics = read('src-tauri', 'src', 'diagnostics.rs')
  const start = shell.indexOf('fn web_process_terminated(')
  assert.ok(start >= 0, 'the web process termination handler is missing')
  const handler = braceBody(shell, start)
  assert.match(handler, /QUITTING\.load\(Ordering::Acquire\)/, 'a quit is treated as a renderer crash')
  assert.match(handler, /lock_vault_if_unlocked\(app\)/, 'a terminated web process does not lock the vault')
  assert.match(
    handler,
    /crate::diagnostics::record_web_process_terminated\(app\)/,
    'a terminated web process is not recorded',
  )
  assert.match(
    handler,
    /let allowed = WEB_PROCESS_RELOAD_GUARD\s*\.lock\(\)\s*\.map\(\|mut guard\| guard\.allow\(\)\)\s*\.unwrap_or\(false\);\s*if allowed \{\s*reload\(\);\s*\}/,
    'the reload is not guarded',
  )
  assert.match(shell, /const WEB_PROCESS_RELOAD_LIMIT: u8 = 2;/, 'the reload guard has no limit')
  assert.match(
    shell,
    /fn secure_window\(window: &WebviewWindow\) -> Result<\(\), String> \{\s*harden_release_webview\(window\);\s*watch_web_process\(window\);/,
    'no window registers the web process watcher',
  )
  const guardStart = shell.indexOf('impl WebProcessReloadGuard {')
  assert.ok(guardStart >= 0, 'the reload guard implementation is missing')
  const guard = braceBody(shell, guardStart)
  assert.match(
    guard,
    /if self\.reloads >= WEB_PROCESS_RELOAD_LIMIT \{\s*return false;\s*\}\s*self\.reloads \+= 1;\s*true/,
    'the reload guard does not stop after its limit',
  )
  assert.match(
    shell,
    /connect_web_process_terminated\(move \|webview, _reason\| \{\s*web_process_terminated\(&app, \|\| webview\.reload\(\)\);/,
    'Linux does not lock and reload when the web process terminates',
  )
  assert.match(
    shell,
    /ProcessFailedEventHandler::create\(Box::new\(move \|_, _\| \{[\s\S]*?web_process_terminated\(&app,[\s\S]*?reload\.Reload\(\)/,
    'Windows does not lock and reload when the web process fails',
  )
  assert.match(shell, /webview\.add_ProcessFailed\(&handler, &mut token\)/, 'Windows never registers the process failure handler')
  assert.match(diagnostics, /pub fn record_web_process_terminated\(app: &AppHandle\)/, 'the renderer crash diagnostic is missing')
  assert.match(
    diagnostics,
    /append_event\(&path, "renderer", "web_process_terminated"\)/,
    'the renderer crash diagnostic does not use the renderer operation',
  )
  assert.match(diagnostics, /"web_process_terminated" => "error"/, 'the renderer crash diagnostic is not classified as an error')
})

test('each desktop webview gets only the Tauri permissions its imports need', () => {
  const main = JSON.parse(read('src-tauri', 'capabilities', 'default.json'))
  const quick = JSON.parse(read('src-tauri', 'capabilities', 'quick-access.json'))
  assert.deepEqual(main.windows, ['main'])
  assert.deepEqual(quick.windows, ['quick-access'])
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
  assert.deepEqual(quick.permissions, [
    'core:event:allow-listen',
    'core:event:allow-unlisten',
    'core:window:allow-hide',
    'core:webview:deny-internal-toggle-devtools',
    'quick-access',
  ])
  for (const capability of [main, quick]) {
    assert.ok(!capability.permissions.includes('core:default'), `${capability.identifier} regained broad core defaults`)
    assert.ok(
      !capability.permissions.some((permission) => typeof permission === 'string' && permission.startsWith('opener:')),
      `${capability.identifier} regained frontend URL-launch authority`,
    )
  }

  const packageJson = JSON.parse(read('package.json'))
  assert.ok(!packageJson.dependencies['@tauri-apps/plugin-opener'], 'the renderer regained the opener client')
  const vaultClient = read('src', 'lib', 'vault.ts')
  assert.doesNotMatch(vaultClient, /@tauri-apps\/plugin-opener|openUrl\(/)
  assert.match(vaultClient, /invoke\('open_external_url', \{ url, purpose \}\)/)
  for (const path of filesMatching(/\.(ts|svelte)$/, join(root, 'src'))) {
    assert.doesNotMatch(
      readFileSync(path, 'utf8'),
      /@tauri-apps\/plugin-dialog/,
      `${relative(root, path)} can open a native file dialog without going through Rust`,
    )
  }
  const externalUrl = read('src-tauri', 'src', 'adapters', 'platform', 'external_url.rs')
  assert.match(externalUrl, /matches!\(parsed\.scheme\(\), "http" \| "https"\)/)
  assert.match(externalUrl, /parsed\.username\(\)\.is_empty\(\)/)
  assert.match(externalUrl, /parsed\.password\(\)\.is_some\(\)/)
  assert.match(externalUrl, /window\.label\(\) != "main"/)
  assert.match(externalUrl, /entry_owns_url\(entry, &parsed\)/)
  assert.match(externalUrl, /support_url_matches\(&parsed, option_env!\("VITE_SESAME_SITE_ORIGIN"\)\)/)
  assert.match(externalUrl, /requested\.path\(\) != "\/support"/)
  assert.match(externalUrl, /"appVersion" \| "diagnosticCode" \| "browserIntegration" \| "requestId"/)

  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  assert.ok(config.app.security.capabilities.includes('quick-access-capability'), 'the quick-access capability is not enabled')

  const build = read('src-tauri', 'build.rs')
  assert.match(build, /app_manifest\(tauri_build::AppManifest::new\(\)\)/, 'custom application commands are still implicitly available')

  const permissions = read('src-tauri', 'permissions', 'desktop.toml')
  const quickPermission = permissions.match(/identifier = "quick-access"([\s\S]*?)(?=\n\[\[permission\]\]|$)/)
  assert.ok(quickPermission, 'the dedicated quick-access application permission is missing')
  assert.deepEqual(
    [...quickPermission[1].matchAll(/"([a-z0-9_]+)"/g)].map((match) => match[1]),
    [
      'get_quick_access_status',
      'search_quick_access_items',
      'copy_quick_access_field',
      'open_quick_access_item',
    ],
  )

  const handler = read('src-tauri', 'src', 'lib.rs')
  const registeredCommands = [...handler.matchAll(/(?:commands::(?:[a-z0-9_]+::)*|clipboard::|desktop_settings::|desktop_shell::|website_icons::|adapters::platform::external_url::)([a-z0-9_]+),/g)]
    .map((match) => match[1])
  const permissionCommands = new Set(
    [...permissions.matchAll(/commands\.allow\s*=\s*\[([\s\S]*?)\]/g)]
      .flatMap((match) => [...match[1].matchAll(/"([a-z0-9_]+)"/g)].map((command) => command[1])),
  )
  assert.deepEqual(
    [...new Set(registeredCommands.filter((command) => !permissionCommands.has(command)))],
    [],
    'a registered custom command has no explicit application permission',
  )

  const quickView = read('src', 'lib', 'ui', 'QuickAccessView.svelte')
  assert.doesNotMatch(quickView, /unlockVault|unlockWithPin|getVaultStatus|getLoginCard/)
  assert.ok(!quick.permissions.includes('website-icons'), 'the quick-access window regained website-icon fetching')
  assert.doesNotMatch(quickView, /WebsiteIcon/, 'the quick-access window renders a website icon it cannot fetch')
  assert.match(quickView, /getQuickAccessStatus/)
  assert.match(quickView, /searchQuickAccessItems/)
  assert.match(quickView, /copyQuickAccessField/)
  assert.doesNotMatch(quickView, /copyToClipboard|getQuickAccessField/, 'the quick-access window holds a copied value')
  assert.match(quickView, /openQuickAccessItem/)
  const quickCommands = read('src-tauri', 'src', 'commands', 'quick_access.rs')
  const quickRules = read('src-tauri', 'sesame-app', 'src', 'application', 'quick_access.rs').split('#[cfg(test)]')[0]
  assert.match(quickRules, /window_label == QUICK_ACCESS_WINDOW/)
  assert.match(quickRules, /session\s*\.as_ref\(\)\s*\.ok_or\("Unlock your vault in Sesame first\."\)/)
  for (const name of ['get_quick_access_status', 'search_quick_access_items', 'copy_quick_access_field', 'open_quick_access_item']) {
    const start = quickCommands.indexOf(`fn ${name}(`)
    assert.ok(start >= 0, `${name} is missing`)
    assert.match(braceBody(quickCommands, start), /require_quick_access\(window\.label\(\)\)\?;/, `${name} no longer requires the quick-access window`)
  }
  assert.match(quickCommands, /quick_access_status_in_state\(/, 'get_quick_access_status no longer runs the application status rule')
  assert.match(quickCommands, /search_quick_access_items_in_state\(/, 'search_quick_access_items no longer runs the application search rule')
  assert.match(quickCommands, /copy_quick_access_field_in_state\(/, 'copy_quick_access_field no longer runs the application copy rule')
  assert.match(quickCommands, /open_quick_access_item_in_state\(/, 'open_quick_access_item no longer runs the application open rule')
  for (const [source, text] of [['command', quickCommands], ['application', quickRules]]) {
    assert.doesNotMatch(text, /VaultSnapshot|LoginCard|backup_codes:\s*|notes:\s*|username:\s*/, `the quick-access ${source} gained a secret-bearing record shape`)
  }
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

function topLevelArguments(slice) {
  const parts = []
  let depth = 0
  let start = 0
  for (let i = 0; i < slice.length; i += 1) {
    const character = slice[i]
    if (character === '(' || character === '[' || character === '{' || character === '<') depth += 1
    else if (character === ')' || character === ']' || character === '}' || character === '>') depth -= 1
    else if (character === ',' && depth === 0) {
      parts.push(slice.slice(start, i))
      start = i + 1
    }
  }
  parts.push(slice.slice(start))
  return parts.map((part) => part.trim()).filter(Boolean)
}

function callerSuppliedBooleanGates(text) {
  const gates = []
  for (const match of text.matchAll(/#\[tauri::command[^\]]*\]\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)\s*\(/g)) {
    const open = text.indexOf('(', match.index + match[0].length - 1)
    const slice = callArgumentSlice(text, open, false)
    if (slice === null) continue
    for (const raw of topLevelArguments(slice)) {
      const parameter = raw.replace(/^#\s*\[[^\]]*\]\s*/, '').replace(/^mut\s+/, '')
      const named = parameter.match(/^([a-z_][a-z0-9_]*)\s*:\s*(.+)$/)
      if (!named || !/^(?:Option\s*<\s*)?bool\s*>?$/.test(named[2])) continue
      if (['confirmed', 'secret', 'reveal'].includes(named[1])) gates.push(`${match[1]}:${named[1]}`)
    }
  }
  return gates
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

const SECRET_BEARING_TYPES = /\b(Card|WifiNetwork|SshKey|SoftwareLicense|DocumentMetadata|CustomRecord|VaultEntry|TaggedItem)\b/

test('no command returns a secret-bearing record outside the gated release module', () => {
  const offenders = []
  for (const path of filesMatching(/\.rs$/, join(root, 'src-tauri', 'src'))) {
    const text = readFileSync(path, 'utf8')
    const file = relative(root, path)
    for (const match of text.matchAll(/#\[tauri::command\]\s*pub(?:\(crate\))?\s+(?:async\s+)?fn\s+(\w+)/g)) {
      const signature = text.slice(match.index, text.indexOf('{', text.indexOf(')', match.index + match[0].length)))
      const returnType = signature.slice(signature.lastIndexOf('->') + 2)
      if (!signature.includes('->') || !SECRET_BEARING_TYPES.test(returnType)) continue
      if (file.endsWith('commands/secret_release.rs') && match[1] === 'get_item_for_edit') continue
      offenders.push(`${file}: ${match[1]}`)
    }
  }
  assert.deepEqual(offenders, [], `commands return a record that can carry plaintext secrets:\n  ${offenders.join('\n  ')}`)
})

test('the record read macro redacts and the gated commands require presence', () => {
  const macro = read('src-tauri', 'src', 'commands', 'record_commands.rs')
  const getStart = macro.indexOf('pub fn $get_fn(')
  assert.ok(getStart >= 0, 'the record read command is missing from the macro')
  const getBody = macro.slice(getStart, macro.indexOf('#[tauri::command]', getStart))
  assert.match(getBody, /RecordView<\$Item>/)
  assert.match(getBody, /record_view_in_state\(/)
  assert.doesNotMatch(getBody, /Ok\(item\.clone\(\)\)/)

  const records = read('src-tauri', 'sesame-app', 'src', 'application', 'records.rs').split('#[cfg(test)]')[0]
  assert.match(records, /pub struct RecordView<T>/)
  assert.match(records, /redacted_view\(record\.clone\(\)\)/)

  const release = read('src-tauri', 'src', 'commands', 'secret_release.rs').split('#[cfg(test)]')[0]
  const reveal = read('src-tauri', 'sesame-app', 'src', 'application', 'reveal.rs').split('#[cfg(test)]')[0]
  const field = reveal.slice(reveal.indexOf('pub fn item_field_in_state('))
  assert.match(field, /if kind\.trim\(\) == "secure_note" \{\s*require_release_presence\(state, presence\)\?;\s*\} else \{\s*require_secret_read_presence_in_session\(state, session, presence\)\?;\s*\}/)
  assert.match(field, /if matches!\(&item, TaggedItem::SecureNote\(note\) if note\.locked\) \{\s*require_release_presence\(state, presence\)\?;\s*\}/)
  const autotype = read('src-tauri', 'src', 'adapters', 'platform', 'autotype.rs').split('#[cfg(test)]')[0]
  const autotypeCreds = braceBody(autotype, autotype.indexOf('fn login_credentials('))
  assert.match(autotypeCreds, /require_secret_read_presence_in_session\(state, session, presence\)\?/)
  assert.ok(
    autotypeCreds.indexOf('require_secret_read_presence_in_session(state, session, presence)?') < autotypeCreds.indexOf('session.open_item('),
    'autotype login_credentials opens the item before the presence check',
  )
  const quickAccessCap = JSON.parse(read('src-tauri', 'capabilities', 'quick-access.json'))
  assert.ok(!quickAccessCap.permissions.includes('desktop-settings'), 'quick-access must not have desktop-settings permission')
  assert.doesNotMatch(
    read('src-tauri', 'capabilities', 'quick-access.json'),
    /get_require_password_for_secrets|set_require_password_for_secrets/,
    'quick-access must not allow strict presence commands',
  )
  for (const name of ['release_item_field', 'check_login_breach']) {
    const start = release.indexOf(`fn ${name}(`)
    assert.ok(start >= 0, `${name} is missing`)
    assert.match(braceBody(release, start), /item_field_in_state\(/, `${name} does not go through the presence-checked release`)
  }
  const copy = braceBody(release, release.indexOf('fn copy_item_field('))
  assert.match(copy, /copy_item_field_in_state\(/, 'copy_item_field does not go through the presence-checked release')
  const copyInState = braceBody(reveal, reveal.indexOf('pub fn copy_item_field_in_state('))
  assert.match(copyInState, /item_field_in_state\(state, presence, id, kind, field\)\?/)
  assert.match(copyInState, /effects\.copy_secret\(value, clear_after_ms\)/)
  const recordWrites = read('src-tauri', 'sesame-app', 'src', 'application', 'record_writes.rs').split('#[cfg(test)]')[0]
  assert.match(recordWrites, /SecretSlots::keep_secrets\(&mut item, &\*existing, &kept\)/, 'the record save no longer keeps unchanged secrets by key')
  assert.match(braceBody(macro, macro.indexOf('pub(crate) fn $save_in_state_fn(')), /save_record_in_state\(/, 'the record save wrapper does not run the application rule')
  assert.match(braceBody(macro, macro.indexOf('pub fn $delete_fn(')), /delete_record_in_state::<\$Item>\(/, 'the record delete command does not run the application rule')
  const quickCommands = read('src-tauri', 'src', 'commands', 'quick_access.rs').split('#[cfg(test)]')[0]
  const quickRules = read('src-tauri', 'sesame-app', 'src', 'application', 'quick_access.rs').split('#[cfg(test)]')[0]
  assert.match(braceBody(quickRules, quickRules.indexOf('fn quick_access_field_in_state(')), /if action\.guarded \{\s*require_secret_read_presence_in_session\(state, session, presence\)\?;/)
  const quickCopy = braceBody(quickCommands, quickCommands.indexOf('fn copy_quick_access_field('))
  assert.match(quickCopy, /copy_quick_access_field_in_state\(/, 'copy_quick_access_field does not go through the application rule')
  const quickCopyInState = braceBody(quickRules, quickRules.indexOf('fn copy_quick_access_field_in_state('))
  assert.match(quickCopyInState, /quick_access_field_in_state\(state, presence, id, field\)\?/)
  assert.match(quickCopyInState, /effects\.copy_secret\(value, clear_after_ms\)/)
  for (const name of ['release_item_field', 'copy_item_field', 'check_login_breach', 'copy_quick_access_field']) {
    assert.match(read('src-tauri', 'src', 'lib.rs'), new RegExp(`commands::${name},`), `${name} is not registered`)
  }
})

test('turning a note lock off needs the presence check and turning it on does not', () => {
  const notes = read('src-tauri', 'src', 'commands', 'secure_notes.rs').split('#[cfg(test)]')[0]
  const rules = read('src-tauri', 'sesame-app', 'src', 'application', 'record_writes.rs').split('#[cfg(test)]')[0]
  const body = braceBody(rules, rules.indexOf('pub fn set_secure_note_lock_in_state('))
  assert.match(body, /if !locked \{\s*require_release_presence\(state, presence\)\?;\s*\}/, 'unlocking a note no longer needs the presence check')
  assert.match(braceBody(notes, notes.indexOf('pub fn set_secure_note_lock(')), /set_secure_note_lock_in_state\(/, 'set_secure_note_lock does not run the application rule')
  assert.match(notes, /item\.locked \|= existing\.locked;/, 'a save can now turn a note lock off')
  assert.match(read('src-tauri', 'src', 'lib.rs'), /commands::set_secure_note_lock,/, 'set_secure_note_lock is not registered')
})

test('only a master password unlock counts as the presence check', () => {
  const callers = [
    ...filesMatching(/\.rs$/, join(root, 'src-tauri', 'src')),
    ...filesMatching(/\.rs$/, join(root, 'src-tauri', 'sesame-app', 'src')),
  ]
    .filter((path) => /grant_after_unlock\(/.test(read(relative(root, path)).split('#[cfg(test)]')[0]))
    .map((path) => relative(root, path).split('\\').join('/'))
    .sort()
  assert.deepEqual(callers, [
    'src-tauri/sesame-app/src/application/lifecycle.rs',
    'src-tauri/sesame-app/src/release.rs',
  ])
  const lifecycle = read('src-tauri', 'sesame-app', 'src', 'application', 'lifecycle.rs').split('#[cfg(test)]')[0]
  assert.equal((lifecycle.match(/grant_after_unlock\(/g) ?? []).length, 1)
  const body = braceBody(lifecycle, lifecycle.indexOf('pub fn unlock_vault_in_state('))
  assert.match(body, /let \(snapshot, epoch\) = unlock_with_derived_key\([\s\S]*\)\?;[\s\S]*presence\.grant_after_unlock\(epoch\);/, 'a master password unlock no longer grants the presence check for the epoch it installed')
  assert.match(body, /finish_unlock\(state, &turn, \|\| \{[\s\S]*presence\.grant_after_unlock\(epoch\);\s*\}\)\?;/, 'a master password unlock grants the presence check outside its last lock check')
  const command = read('src-tauri', 'src', 'commands', 'lifecycle.rs').split('#[cfg(test)]')[0]
  assert.match(braceBody(command, command.indexOf('pub async fn unlock_vault(')), /unlock_vault_in_state\(/, 'the unlock command no longer runs the master password unlock')
})

test('every way of locking goes through a lock that cancels an unlock in progress', () => {
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const guard = read('src-tauri', 'src', 'adapters', 'platform', 'session_guard.rs')
  const lib = read('src-tauri', 'src', 'lib.rs')
  const updater = read('src-tauri', 'src', 'commands', 'updater.rs')
  const backups = read('src-tauri', 'src', 'commands', 'backups.rs')
  assert.match(braceBody(shell, shell.indexOf('pub fn lock_vault_if_unlocked(')), /lifecycle::lock_if_unlocked\(/, 'a conditional lock skips an unlock in progress')
  assert.match(braceBody(shell, shell.indexOf('pub fn lock_vault(')), /lock_and_notify\(/)
  assert.match(shell, /"sesame\.lock" => lock_vault\(app\)/, 'the tray no longer locks')
  assert.match(braceBody(shell, shell.indexOf('fn web_process_terminated(')), /lock_vault_if_unlocked\(app\)/, 'a webview crash no longer locks')
  assert.equal((guard.match(/lock_vault_if_unlocked\(&app\)/g) ?? []).length, 2, 'the screen lock, sleep or idle check no longer locks')
  assert.match(lib, /ExitRequested[\s\S]{0,120}lock_vault_if_unlocked\(app\)/, 'exit no longer locks')
  assert.match(updater, /lock_vault_if_unlocked\(&app\)/, 'installing an update no longer locks')
  assert.match(braceBody(backups, backups.indexOf('pub fn lock_vault(')), /lock_and_notify\(/, 'the lock command no longer locks')
  const core = read('src-tauri', 'sesame-core', 'src', 'lib.rs')
  for (const name of ['lock_for_lifecycle', 'begin_destructive_lifecycle_change', 'apply_lifecycle_replacement', 'lock_if_unlocked']) {
    assert.match(braceBody(core, core.indexOf(`pub fn ${name}`)), /self\.mark_locked\(\)/, `${name} no longer cancels an unlock in progress`)
  }
  const lock = braceBody(core, core.indexOf('pub fn lock_for_lifecycle('))
  assert.ok(lock.indexOf('self.mark_locked()') < lock.indexOf('drop(session)'), 'a lock advances the epoch after it lets go of the session')
})

test('every command that derives a key from a secret runs off the window thread', () => {
  const sources = {
    lifecycle: read('src-tauri', 'src', 'commands', 'lifecycle.rs').split('#[cfg(test)]')[0],
    backups: read('src-tauri', 'src', 'commands', 'backups.rs').split('#[cfg(test)]')[0],
  }
  const commands = {
    lifecycle: ['create_vault', 'resume_recovery_setup', 'complete_recovery_setup', 'unlock_recovery_vault', 'set_unlock_pin', 'unlock_pin_vault', 'unlock_vault', 'change_master_password'],
    backups: ['delete_local_vault', 'verify_backup', 'restore_backup'],
  }
  for (const [file, names] of Object.entries(commands)) {
    for (const name of names) {
      const start = sources[file].indexOf(`pub async fn ${name}(`)
      assert.notEqual(start, -1, `${name} is no longer an async command`)
      assert.match(braceBody(sources[file], start), /off_window_thread\(app, /, `${name} derives its key on the window thread`)
    }
  }
  assert.match(sources.lifecycle, /tauri::async_runtime::spawn_blocking\(move \|\| work\(&app\)\)/)
  const unlock = read('src-tauri', 'sesame-app', 'src', 'application', 'lifecycle.rs').split('#[cfg(test)]')[0]
  const derived = braceBody(unlock, unlock.indexOf('pub fn unlock_with_derived_key('))
  assert.ok(derived.indexOf('derive(&read)') < derived.indexOf('state\n        .session\n        .lock()'), 'the unlock derives its key while it holds the vault session')
  assert.match(derived, /if state\.session_epoch\(\) != epoch \|\| state\.lock_generation\(\) != turn\.lock_generation \{\s*return Err\(LOCKED_DURING_UNLOCK\.into\(\)\);/, 'a lock during the derivation no longer wins over the unlock')
  assert.match(braceBody(unlock, unlock.indexOf('pub fn confirm_unlock_survived(')), /finish_unlock\(state, turn, /, 'an unlock that lost to a lock can still be reported as a success')
  const finish = braceBody(unlock, unlock.indexOf('pub fn finish_unlock<'))
  assert.match(finish, /if session\.is_some\(\) && state\.lock_generation\(\) == turn\.lock_generation \{\s*let committed = commit\(\);\s*drop\(session\);/, 'an unlock that lost to a lock can still be reported as a success')
  const begin = braceBody(unlock, unlock.indexOf('pub fn begin_unlock('))
  assert.ok(begin.indexOf('state.lock_generation()') < begin.indexOf('.unlock_gate'), 'an unlock reads the lock generation only after it waited for its turn')
})

test('the window never keeps a secret value in a record view', () => {
  const vault = read('src', 'lib', 'vault.ts')
  const loader = vault.slice(vault.indexOf('async get(id: string): Promise<SecretView<TItem>>'), vault.indexOf('async getForEdit('))
  assert.match(loader, /previewRedacted\(config\.kind, item\)/)
  assert.match(loader, /invoke<SecretView<TItem>>\(`get_\$\{config\.kind\}`/)
  const login = read('src', 'lib', 'controllers', 'login-controller.ts')
  assert.doesNotMatch(login, /checkPasswordBreach/, 'the login breach check sends a revealed password through the window')
  const copyPassword = login.slice(login.indexOf('async function copyPassword('), login.indexOf('async function copyLoginSecret('))
  assert.doesNotMatch(copyPassword, /copyToClipboard|revealLoginSecret|readPassword/, 'the login password copy passes the value through the window')
  const fields = read('src', 'lib', 'item-fields.ts')
  assert.doesNotMatch(fields, /\{\s*secret:\s*true/, 'a detail field marks itself secret without going through secretField')
})

test('caller-supplied boolean gates on the command surface stay pinned', () => {
  const gates = filesMatching(/\.rs$/, join(root, 'src-tauri', 'src'))
    .flatMap((path) => callerSuppliedBooleanGates(readFileSync(path, 'utf8')))
    .sort()
  assert.deepEqual(
    gates,
    [],
    'a command gained a caller-supplied boolean authorization gate; confirmation state must live in backend state',
  )
})

test('desktop OS and reusable HTTP adapters stay in their named Rust boundaries', () => {
  const rustFiles = filesMatching(/\.rs$/, join(root, 'src-tauri', 'src'))
  const platformOffenders = rustFiles
    .filter((path) => readFileSync(path, 'utf8').includes('windows_sys::'))
    .map((path) => relative(root, path).replaceAll('\\', '/'))
    .filter((path) => !path.startsWith('src-tauri/src/adapters/platform/'))
  assert.deepEqual(platformOffenders, [], `windows-sys escaped the platform adapters:\n${platformOffenders.join('\n')}`)

  const networkOffenders = rustFiles
    .filter((path) => /(?:use\s+reqwest|reqwest::)/.test(readFileSync(path, 'utf8')))
    .map((path) => relative(root, path).replaceAll('\\', '/'))
    .filter((path) => !path.startsWith('src-tauri/src/adapters/network/'))
  assert.deepEqual(networkOffenders, [], `reqwest escaped the network adapters:\n${networkOffenders.join('\n')}`)

  const adapterRoot = read('src-tauri', 'src', 'adapters', 'mod.rs')
  assert.match(adapterRoot, /mod network;/)
  assert.match(adapterRoot, /mod platform;/)
})

test('the updater VM lab is ephemeral, loopback-only, and cannot alter shipping transport', () => {
  const prepare = read('tools', 'prepare-updater-vm-lab.mjs')
  const serve = read('tools', 'serve-updater-vm-lab.mjs')
  const verify = read('tools', 'verify-updater-vm-lab.mjs')
  const shippingConfig = read('src-tauri', 'tauri.conf.json')

  assert.match(prepare, /outputLocation\.startsWith\(`\.\.\$\{sep\}`\)/)
  assert.match(prepare, /await rm\(privateDirectory, \{ recursive: true, force: true \}\)/)
  assert.match(prepare, /if \(!completed\) await rm\(output, \{ recursive: true, force: true \}\)/)
  assert.match(prepare, /const host = '127\.0\.0\.1'/)
  assert.match(prepare, /SESAME_UPDATE_MANIFEST_URL: `http:\/\/\$\{host\}:\$\{port\}\/latest\.json`/)
  assert.match(prepare, /SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK: '1'/)
  assert.match(prepare, /dangerousInsecureTransportProtocol: true/)
  assert.match(serve, /config\.host !== '127\.0\.0\.1'/)
  assert.match(serve, /url\.pathname === '\/latest\.json'/)
  assert.match(serve, /timingSafeEqual/)
  assert.match(verify, /Relabelled manifest does not isolate the version-label attack/)
  assert.match(verify, /Private-key-shaped payload remains/)
  assert.doesNotMatch(shippingConfig, /dangerousInsecureTransportProtocol/)
})

test('no release workflow enables the insecure loopback update path', () => {
  const workflowDirectory = join(root, '.github', 'workflows')
  const releaseWorkflows = readdirSync(workflowDirectory).filter((name) => /^release-.*\.ya?ml$/.test(name))
  assert.ok(releaseWorkflows.length >= 2, `expected the tagged-release workflows, found ${releaseWorkflows.length}`)
  const offenders = releaseWorkflows.filter((name) =>
    readFileSync(join(workflowDirectory, name), 'utf8').includes('SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK'))
  assert.deepEqual(offenders, [], `a release workflow enables the loopback-only insecure update path:\n  ${offenders.join('\n  ')}`)
})

test('the Windows update installer runs only from a file Sesame holds shut', () => {
  const updater = read('src-tauri', 'src', 'commands', 'updater.rs')
  const install = read('src-tauri', 'src', 'adapters', 'platform', 'update_install.rs')
  const windowsInstall = updater.slice(updater.indexOf('#[cfg(windows)]\nasync fn install_verified'))
  const otherInstall = updater.slice(updater.indexOf('#[cfg(not(windows))]\nasync fn install_verified'), updater.indexOf('#[cfg(windows)]\nconst INSTALLER_HOLD'))

  assert.ok(windowsInstall.length > 0 && otherInstall.length > 0, 'both install paths must exist')
  assert.doesNotMatch(windowsInstall, /\.install\(/, 'Windows must not use the plugin install, which writes and closes the file before starting it')
  assert.match(otherInstall, /\.install\(&bytes\)/)
  const verify = windowsInstall.indexOf('.verify(&bytes)')
  const stage = windowsInstall.indexOf('stage_installer(')
  const hold = windowsInstall.indexOf('.hold(&artifact)')
  const launch = windowsInstall.indexOf('.launch(&parameters)')
  const wait = windowsInstall.indexOf('handoff_result(started.hand_off(INSTALLER_HOLD))?')
  const exit = windowsInstall.indexOf('std::process::exit(0)')
  assert.ok(verify >= 0 && verify < stage && stage < hold && hold < launch && launch < wait && wait < exit,
    'Windows must check the signature, stage, hold, start and wait, in that order, before it exits')
  const handedOver = windowsInstall.slice(wait, exit)
  const relock = handedOver.indexOf('crate::desktop_shell::lock_vault_if_unlocked(&app);')
  const recancel = handedOver.indexOf('crate::browser_fill::cancel_pending_approvals(&app);')
  assert.ok(relock >= 0 && recancel >= 0 && relock < handedOver.indexOf('app.cleanup_before_exit()') && recancel < handedOver.indexOf('app.cleanup_before_exit()'),
    'a vault unlocked again while the installer started must be locked, and its approvals cancelled, before Sesame exits')
  assert.doesNotMatch(windowsInstall, /started\.wait\(/, 'waiting for the installer to exit keeps Sesame running into its running app check')
  assert.match(windowsInstall, /let _held = /, 'the held installer must stay in scope until the process exits')

  const production = install.slice(0, install.indexOf('#[cfg(test)]\nmod tests'))
  assert.ok(production.length > 0 && production.includes('fn launch_path'))
  assert.doesNotMatch(production, /FILE_SHARE_DELETE/, 'no handle on the installer or its folder may allow delete or rename')
  assert.match(production, /\.create_new\(true\)\s*\.share_mode\(0\)/, 'the installer is written once with no sharing')
  assert.match(production, /\.read\(true\)\s*\.share_mode\(FILE_SHARE_READ\)\s*\.custom_flags\(FILE_FLAG_OPEN_REPARSE_POINT\)/,
    'the held handle allows only readers and does not follow a link')
  assert.match(production, /\.share_mode\(FILE_SHARE_READ \| FILE_SHARE_WRITE\)\s*\.custom_flags\(FILE_FLAG_BACKUP_SEMANTICS \| FILE_FLAG_OPEN_REPARSE_POINT\)/,
    'the folder handle forbids rename and does not follow a junction')
  assert.match(production, /if !matches_receipt\(&contents, artifact\)/, 'the held bytes are checked against the signed receipt')
  assert.match(production, /SEE_MASK_NOCLOSEPROCESS \| SEE_MASK_NOASYNC/)
  assert.match(production, /match unsafe \{ WaitForInputIdle\(self\.process, milliseconds\) \} \{\n\s+0 => InstallerState::Ready,/, 'Sesame leaves once the installer has its window, which NSIS opens only after it holds its own file')
  assert.match(production, /#\[cfg\(test\)\]\n\s+pub\(crate\) fn wait\(/, 'only the tests wait for the installer to exit')
  assert.match(production, /fn start<T>\(&self, launcher/)
  for (const name of [
    'a_held_installer_cannot_be_renamed_deleted_or_written',
    'the_launcher_runs_while_the_handle_still_forbids_rename_and_delete',
    'hold_refuses_while_another_program_keeps_a_write_handle',
    'hold_refuses_while_another_program_keeps_a_delete_handle',
    'hold_refuses_bytes_changed_after_staging',
    'hold_refuses_a_file_swapped_in_after_staging',
    'hold_refuses_a_link_swapped_in_after_staging',
    'staging_refuses_a_folder_that_already_exists',
    'staging_refuses_a_folder_swapped_for_a_junction',
    'a_failed_or_refused_install_removes_its_folder',
    'a_real_program_starts_from_a_held_file_and_gets_its_arguments',
    'the_handoff_returns_when_a_program_exits_before_it_has_a_window',
    'staging_leaves_alone_a_file_it_did_not_create',
  ]) {
    assert.match(install, new RegExp(`#\\[test\\]\\s*fn ${name}\\(`), `missing Windows test ${name}`)
  }
  assert.match(install, /#\[cfg\(all\(test, windows\)\)\]\nmod windows_tests/)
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

test('desktop updates use an account-independent signed static manifest', () => {
  const updater = read('src-tauri', 'src', 'commands', 'updater.rs')
  const applicationUpdater = read('src-tauri', 'sesame-app', 'src', 'application', 'updater.rs')
  const publicUpdates = read('src-tauri', 'src', 'adapters', 'network', 'public_updates.rs')
  const build = read('src-tauri', 'build.rs')
  const settings = read('src', 'lib', 'ui', 'AboutSettings.svelte')
  const app = read('src', 'App.svelte')
  const settingsController = read('src', 'lib', 'controllers', 'settings-controller.ts')
  const manifestTool = read('tools', 'create-static-update-manifest.mjs')
  const workflow = read('.github', 'workflows', 'release-early-access.yml')

  assert.doesNotMatch(updater, /read_service_(?:connection|token)|Authorization|\/v1\/desktop\/updates/)
  assert.match(updater, /adapters::network::public_updates::check\(app\)/)
  assert.match(updater, /updater_trust\(\)\?/)
  assert.match(updater, /verify_update_manifest\(/)
  assert.match(updater, /verify_artifact_digest\(/)
  assert.doesNotMatch(updater, /fn verify_candidate_receipt/)
  assert.doesNotMatch(updater, /fn verify_set_candidate_claims/)
  assert.doesNotMatch(updater, /fn verify_v3_candidate_claims/)
  assert.match(applicationUpdater, /pub fn updater_trust/)
  assert.match(applicationUpdater, /pub fn verify_candidate_receipt/)
  assert.match(applicationUpdater, /fn verify_set_candidate_claims/)
  assert.match(applicationUpdater, /fn verify_v3_candidate_claims/)
  assert.match(applicationUpdater, /pub fn verify_artifact_digest/)
  assert.match(publicUpdates, /option_env!\("SESAME_UPDATE_MANIFEST_URL"\)/)
  assert.match(publicUpdates, /parsed\.scheme\(\) == "https"/)
  assert.match(publicUpdates, /SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK/)
  assert.match(publicUpdates, /url::Host::Ipv4\(ip\) => ip\.is_loopback\(\)/)
  assert.match(publicUpdates, /url::Host::Ipv6\(ip\) => ip\.is_loopback\(\)/)
  assert.match(build, /cargo:rerun-if-env-changed=SESAME_UPDATE_MANIFEST_URL/)
  assert.match(settings, /needs no Sesame account/)
  assert.doesNotMatch(settings, /!serviceConnection\.connected[^\n]*onCheckForUpdate/)
  assert.match(settingsController, /if \(backgroundCheck \|\| current\.updateWorking \|\| !current\.updateChecksEnabled\) return/)
  assert.match(settingsController, /if \(!userInitiated && \(current\.updateWorking \|\| !current\.updateChecksEnabled\)\) return/)
  assert.match(settingsController, /UPDATE_CHECK_INTERVAL_MS = 24 \* 60 \* 60 \* 1000/)
  assert.match(updater, /let manifest = if reads_update_manifest\(std::env::consts::OS\) \{/)
  assert.match(updater, /classify_manifest\(fetched, \|release\| \{\n\s+verify_update_manifest\(/, 'the check verifies the receipt of every manifest that offers an update')
  assert.match(updater, /fn reads_update_manifest\(os: &str\) -> bool \{\n\s+updater_platform_for\(os\)\.is_ok\(\)/)
  assert.match(app, /attention=\{settingsSectionsNeedingAttention\}/, 'Settings gets the sections that need attention')
  assert.match(app, /attentionViews=\{settingsSectionsNeedingAttention\.length \? \['settings'\] : \[\]\}/, 'the rail gets the same dot')
  assert.match(app, /\$: settingsSectionsNeedingAttention = settingsAttention\(\$settingsState\.serviceConnection, \$settingsState\.serviceAccount, updateSummary\)/)
  const linuxRelease = read('.github', 'workflows', 'release-linux-early-access.yml')
  for (const name of ['SESAME_UPDATE_FRESHNESS_URL', 'SESAME_UPDATE_FRESHNESS_PUBLIC_KEY', 'SESAME_UPDATE_FRESHNESS_KEY_ID']) {
    assert.match(linuxRelease, new RegExp(`\\n {6}${name}: `), `${name} reaches the Linux build`)
  }
  for (const name of ['SESAME_UPDATE_FRESHNESS_URL', 'SESAME_UPDATE_FRESHNESS_PUBLIC_KEY', 'SESAME_UPDATE_FRESHNESS_KEY_ID']) {
    assert.match(workflow, new RegExp(`\\$required = [^\\n]*'${name}'`), `the Windows build refuses to run without ${name}`)
  }
  const freshnessCheck = linuxRelease.indexOf('Require the update freshness configuration')
  assert.ok(freshnessCheck > 0 && freshnessCheck < linuxRelease.indexOf('- name: Build the immutable deb and rpm'), 'the Linux build refuses to run without the freshness key')
  assert.match(manifestTool, /const target = `\$\{candidate\.platform\}-\$\{candidate\.architecture\}-\$\{artifact\.format\}`/)
  assert.match(manifestTool, /candidateReceipt/)
  assert.match(manifestTool, /SESAME_PUBLIC_UPDATE_ARTIFACT_URL/)
  assert.match(workflow, /create-static-update-manifest\.mjs \$candidate candidate-receipt\/latest\.json/)
  assert.match(workflow, /SESAME_RELEASE_CANDIDATE_PUBLIC_KEY/)
  const commands = workflow
    .split('\n')
    .filter((line) => !/^\s*echo\b/.test(line))
    .join('\n')
  assert.doesNotMatch(commands, /gh release create|softprops\/action-gh-release/, 'the release workflow creates a GitHub release')
})

test('every file command resolves its path through a Rust-issued choice', () => {
  const commands = [
    ['backups.rs', 'backups.rs', 'export_backup'],
    ['backups.rs', 'backups.rs', 'export_vault_csv'],
    ['backups.rs', 'backups.rs', 'export_recovery_kit'],
    ['backups.rs', 'backups.rs', 'inspect_backup'],
    ['backups.rs', 'backups.rs', 'verify_backup'],
    ['backups.rs', 'backups.rs', 'restore_backup'],
    ['imports.rs', 'imports.rs', 'preview_import'],
    ['support.rs', null, 'export_diagnostics'],
    ['support.rs', null, 'save_diagnostics_report'],
  ]
  for (const [file, applicationFile, command] of commands) {
    const source = read('src-tauri', 'src', 'commands', file)
    const sync = source.indexOf(`pub fn ${command}(`)
    const start = sync >= 0 ? sync : source.indexOf(`pub async fn ${command}(`)
    assert.ok(start >= 0, `${command} does not exist in ${file}`)
    const next = source.indexOf('\n#[tauri::command]', start)
    const body = source.slice(start, next === -1 ? source.length : next)
    const resolution = command === 'restore_backup' ? /claim\(/ : /resolve_path\(/
    if (applicationFile === null) {
      assert.match(body, resolution, `${command} takes a file path without a Rust-issued choice`)
      continue
    }
    assert.match(
      body,
      new RegExp(`\\b${command}_in_state\\(`),
      `${command} does not call its application rule`,
    )
    const application = read('src-tauri', 'sesame-app', 'src', 'application', applicationFile)
    const applicationStart = application.indexOf(`pub fn ${command}_in_state(`)
    assert.ok(applicationStart >= 0, `${command}_in_state does not exist in the application module`)
    const applicationNext = application.indexOf('\npub fn ', applicationStart)
    const applicationBody = application.slice(applicationStart, applicationNext === -1 ? application.length : applicationNext)
    assert.match(
      applicationBody,
      resolution,
      `${command} takes a file path without a Rust-issued choice`,
    )
  }

  const selection = read('src-tauri', 'src', 'commands', 'file_selection.rs')
  const choices = read('src-tauri', 'sesame-app', 'src', 'application', 'file_choices.rs')
  const resolveStart = choices.indexOf('pub fn resolve_path(')
  assert.ok(resolveStart >= 0, 'resolve_path is missing from the application module')
  const resolveBody = braceBody(choices, resolveStart)
  assert.match(
    resolveBody,
    /#\[cfg\(feature = "wdio"\)\][\s\S]*PathBuf::from\(path\)[\s\S]*#\[cfg\(not\(feature = "wdio"\)\)\]/,
    'the raw path bypass is not confined to the wdio feature',
  )
  assert.match(
    selection,
    /#\[cfg\(feature = "wdio"\)\]\s*#\[tauri::command\]\s*pub fn wdio_issue_file_choice/,
    'the file-choice test bridge is not confined to the wdio feature',
  )
})

test('the restore gate redeems a Rust-issued file choice and never a raw path', () => {
  const gate = read('tools', 'run-vault-restore-gate.mjs')
  const calls = [...gate.matchAll(/bridge\.call\('restore_backup'/g)]
  assert.ok(calls.length > 0, 'the restore gate never calls restore_backup')
  for (const call of calls) {
    const args = callArgumentSlice(gate, call.index + 'bridge.call'.length)
    assert.ok(args, 'a restore_backup call could not be read')
    assert.match(args, /\btoken\b/, 'a restore_backup call does not pass a Rust-issued token')
    assert.doesNotMatch(args, /\bsource\b/, 'a restore_backup call still passes a raw source path')
  }
  assert.match(
    gate,
    /bridge\.call\('wdio_issue_file_choice'/,
    'the restore gate never asks the Rust bridge for a file choice',
  )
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

  assert.match(cargo, /^wdio = \["sesame-app\/wdio"\]$/m, 'the test-only Rust feature is missing')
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
  const diagnostics = read('src-tauri', 'src', 'diagnostics.rs')
  const allowedOperation = allowlistOf(diagnostics, 'allowed_operation')
  const allowedCode = allowlistOf(diagnostics, 'allowed_code')
  const allowedBrowserHost = allowlistOf(diagnostics, 'allowed_browser_host_code')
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

  for (const path of [...filesMatching(/\.rs$/, join(root, 'src-tauri', 'src')), ...filesMatching(/\.rs$/, join(root, 'src-tauri', 'sesame-app', 'src'))]) {
    const text = readFileSync(path, 'utf8')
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

test('the vault key page fallback is reported once per installed key', () => {
  const vault = read('src-tauri', 'src', 'vault', 'mod.rs')
  const lifecycle = read('src-tauri', 'src', 'commands', 'lifecycle.rs')
  const applicationLifecycle = read('src-tauri', 'sesame-app', 'src', 'application', 'lifecycle.rs')
  const applicationUnlock = read('src-tauri', 'sesame-app', 'src', 'application', 'unlock.rs')
  const effects = read('src-tauri', 'src', 'adapters', 'desktop_effects.rs')
  const applicationSyncAdopt = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_adopt.rs')
  const diagnostics = read('src-tauri', 'src', 'diagnostics.rs')

  assert.match(vault, /pub fn report_key_page_fallback\(app: &tauri::AppHandle, unlocked: &UnlockedVault\)/)
  assert.match(vault, /if unlocked\.key_uses_page_fallback\(\) \{/)
  assert.match(vault, /record_vault_key_fallback\(app, "key_page_fallback"\)/)
  assert.match(diagnostics, /"key_page_fallback" => "warn"/)

  for (const entry of ['change_master_password_in_state', 'change_master_password_before_a_key_change_in_state']) {
    const entryStart = applicationUnlock.indexOf(`fn ${entry}(`)
    assert.ok(entryStart >= 0, `${entry} is missing from the application unlock rules`)
    assert.match(braceBody(applicationUnlock, entryStart), /change_master_password_with\(/, `${entry} does not run the shared password change`)
    assert.match(braceBody(lifecycle, lifecycle.indexOf('fn change_master_password(')), new RegExp(`${entry}\\(`), `change_master_password does not run ${entry}`)
  }
  for (const [name, rule, called = rule] of [
    ['create_vault', 'create_vault_in_state'],
    ['change_master_password', 'change_master_password_with', 'change_master_password_in_state'],
  ]) {
    const ruleStart = applicationUnlock.indexOf(`fn ${rule}(`)
    assert.ok(ruleStart >= 0, `${rule} is missing from the application unlock rules`)
    assert.match(
      braceBody(applicationUnlock, ruleStart),
      /report_key_page_fallback\(/,
      `${rule} does not report a key page fallback`,
    )
    const commandStart = lifecycle.indexOf(`fn ${name}(`)
    assert.ok(commandStart >= 0, `${name} is missing from lifecycle.rs`)
    assert.match(
      braceBody(lifecycle, commandStart),
      new RegExp(`${called}\\(`),
      `${name} does not run the application rule`,
    )
  }
  const install = applicationLifecycle.indexOf('fn install_unlocked_session(')
  assert.ok(install >= 0, 'install_unlocked_session is missing from the application lifecycle')
  assert.match(
    braceBody(applicationLifecycle, install),
    /report_key_page_fallback\(/,
    'install_unlocked_session does not report a key page fallback',
  )
  assert.match(
    braceBody(effects, effects.indexOf('fn report_key_page_fallback(')),
    /crate::vault::report_key_page_fallback\(/,
    'the desktop effect no longer reports the key page fallback',
  )
  const adopt = applicationSyncAdopt.indexOf('fn finish_adoption_in_state(')
  assert.ok(adopt >= 0, 'finish_adoption_in_state is missing from the application sync_adopt')
  assert.match(
    braceBody(applicationSyncAdopt, adopt),
    /report_key_page_fallback\(/,
    'finish_adoption_in_state does not report a key page fallback',
  )
  const applicationJoin = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_join.rs')
  const syncPairingCommand = read('src-tauri', 'src', 'commands', 'sync_pairing.rs')
  assert.match(
    braceBody(applicationJoin, applicationJoin.indexOf('fn complete_join(')),
    /adopt_join_journal\(/,
    'the join rule does not finish through the join journal',
  )
  assert.match(
    braceBody(applicationJoin, applicationJoin.indexOf('fn adopt_join_journal(')),
    /finish_adoption_in_state\(/,
    'the join rule does not adopt through the application rule that reports the key page fallback',
  )
  assert.match(
    syncPairingCommand,
    /join_with_code_in_state\(/,
    'the join command does not run the application join rule',
  )

  const core = read('src-tauri', 'sesame-core', 'src', 'vault_key.rs')
  assert.match(core, /pub fn uses_page_fallback\(&self\) -> bool \{/)
})

test('the vault key argument is wiped before a failed platform store can return early', () => {
  const core = read('src-tauri', 'sesame-core', 'src', 'vault_key.rs')
  const start = core.indexOf('pub fn new(mut key: [u8; 32])')
  assert.ok(start >= 0, 'VaultKey::new no longer takes the key as a mutable array')
  const body = braceBody(core, start)
  assert.doesNotMatch(body, /StoredKey::new\(key\)\s*\?/, 'a failed store would skip the wipe of the caller-side key')
  assert.match(body, /StoredKey::new\(key\);\s*key\.zeroize\(\);/)
})

test('every allowlisted diagnostic code has an explicit severity classification', () => {
  const diagnostics = read('src-tauri', 'src', 'diagnostics.rs')
  const allowed = new Set([
    ...allowlistOf(diagnostics, 'allowed_code'),
    ...allowlistOf(diagnostics, 'allowed_browser_host_code'),
  ])
  const classified = severityCodes(diagnostics)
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

test('the recovery kit wait reads server time, never the local clock', () => {
  const source = readFileSync(join(root, 'src-tauri', 'src', 'commands', 'recovery_replacement.rs'), 'utf8')
  const rules = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'application', 'recovery_replacement.rs'), 'utf8')
  assert.match(source, /trusted_time\([^)]*\)[^;]*\.await\?\.latest/, 'a recovery kit request must record the later server time')
  assert.match(source, /trusted_time\([^)]*\)[^;]*\.await\?\.earliest/, 'issuing a recovery kit must use the earlier server time')
  for (const file of [source, rules]) {
    assert.doesNotMatch(file, /SystemTime|Utc::now|Local::now|Instant::now|unix_timestamp/, 'the recovery kit wait read the local clock')
  }
  for (const rule of [
    'pending_recovery_replacement_in_state',
    'begin_recovery_replacement_request_in_state',
    'begin_recovery_replacement_completion_in_state',
    'cancel_recovery_replacement_in_state',
    'complete_recovery_replacement_in_state',
    'recovery_replacement_status',
  ]) {
    assert.match(source, new RegExp(`${rule}\\(`), `the recovery replacement commands do not run ${rule}`)
  }
  const time = readFileSync(join(root, 'src-tauri', 'src', 'adapters', 'network', 'trusted_time.rs'), 'utf8').split('#[cfg(test)]\nmod tests')[0]
  assert.doesNotMatch(time, /SystemTime|Utc::now|Local::now|Instant::now|unix_timestamp/, 'the time sources read the local clock')
  assert.match(time, /COMPANY_SOURCES: \[&str; 2\]/, 'the wait no longer starts from the two company sources')
  assert.match(time, /Reading::At\(first\),\s*Reading::At\(second\)\)\s*=>\s*within_tolerance\(first, second\)/, 'two answering company sources no longer have to agree with each other')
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

test('every window refuses webview downloads', () => {
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const handlers = [...shell.matchAll(/\.on_download\(([\s\S]*?)\)\s*(?:\.|;)/g)]
  assert.equal(handlers.length, 2, 'both window builders must set a download handler')
  for (const handler of handlers) assert.match(handler[1], /^\|_, _\| false$/, 'a window lets a webview download a file')
  assert.match(shell, /\.on_download\(\|_, _\| false\)\s*\.on_new_window/, 'the rebuilt main window does not refuse downloads')
  const quick = shell.split('fn ensure_quick_access_window')[1]?.split('\nfn ')[0] ?? ''
  assert.match(quick, /\.on_download\(\|_, _\| false\)/, 'the quick access window does not refuse downloads')

  for (const path of filesMatching(/\.(ts|svelte)$/, join(root, 'src'))) {
    assert.doesNotMatch(
      readFileSync(path, 'utf8'),
      /\bdownload\s*=\s*[{"']|\.download\s*=/,
      `${relative(root, path)} can start a webview download from the page`,
    )
  }
  const editor = read('src', 'lib', 'ui', 'DocumentEditor.svelte')
  assert.doesNotMatch(editor, /data:\$\{|attachment\.data\b/, 'the document editor builds a data URL from attachment bytes')
  assert.match(editor, /onSaveAttachment\(attachment\.id\)/, 'the document editor does not route a save through the main process')
})

test('a document attachment is saved from the vault through a native dialog', () => {
  const documents = read('src-tauri', 'src', 'commands', 'documents.rs')
  const start = documents.indexOf('pub async fn save_document_attachment(')
  assert.ok(start >= 0, 'save_document_attachment is missing')
  const open = documents.indexOf('(', start)
  const parameters = callArgumentSlice(documents, open, false)
  assert.ok(parameters, 'save_document_attachment has no argument list')
  const names = topLevelArguments(parameters).map((parameter) => parameter.match(/([a-z_][a-z0-9_]*)\s*:/)?.[1])
  assert.deepEqual(names, ['app', 'window', 'document_id', 'attachment_id', 'state'])
  assert.match(parameters, /window:\s*WebviewWindow/, 'the command cannot see which window called it')
  assert.doesNotMatch(parameters, /data|destination|path/i, 'the page can choose attachment bytes or a target path')
  const body = braceBody(documents, start, false)
  assert.match(body, /window\.label\(\) != "main"/, 'the command does not refuse a non-main window')
  assert.match(body, /attachment_for_save\(/, 'the command does not read the attachment through the application decision')
  assert.match(body, /\.blocking_save_file\(\)/, 'the command does not show a native save dialog')
  assert.match(body, /write_export_file\(/, 'the command does not write through the private export helper')
  assert.doesNotMatch(body, /save_dialog|destination:\s*String|path:\s*String/, 'the page can name the saved file')

  const applicationRoot = join(root, 'src-tauri', 'sesame-app', 'src', 'application')
  for (const name of readdirSync(applicationRoot)) {
    assert.doesNotMatch(readFileSync(join(applicationRoot, name), 'utf8'), /\btauri\b/, `application/${name} reaches into Tauri`)
  }
  const decision = read('src-tauri', 'sesame-app', 'src', 'application', 'document_attachments.rs')
  assert.match(decision, /Unlock your vault before saving an attachment\./)
  assert.match(decision, /That saved document no longer exists\./)
  assert.match(decision, /That attachment no longer exists\./)

  const permissions = applicationPermissions()
  assert.ok(permissions.get('vault-edit').includes('save_document_attachment'), 'the main window cannot reach the save command')
  assert.ok(!permissions.get('quick-access').includes('save_document_attachment'), 'the quick access window can reach the save command')
  assert.match(read('src-tauri', 'src', 'lib.rs'), /commands::save_document_attachment,/, 'save_document_attachment is not registered')
})

test('the Windows release webview refuses permissions and password autosave', () => {
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const start = shell.indexOf('fn harden_release_webview(')
  assert.ok(start >= 0, 'harden_release_webview is missing')
  const body = braceBody(shell, start, false)
  assert.match(body, /ICoreWebView2Settings4/, 'password autosave is not turned off through the settings interface')
  assert.match(body, /SetIsPasswordAutosaveEnabled\(false\)/, 'password autosave is not turned off')
  assert.match(body, /add_PermissionRequested\(/, 'the webview does not observe permission requests')
  assert.match(body, /COREWEBVIEW2_PERMISSION_STATE_DENY/, 'a permission request is not refused')
  assert.match(body, /PermissionRequestedEventHandler::create\(/, 'the permission handler is not built through the WebView2 callback')
})

test('release Windows builds remove the WebView2 overrides before the webview starts', () => {
  const rust = read('src-tauri', 'src', 'lib.rs')
  const block = rust.match(/#\[cfg\(all\(windows, not\(debug_assertions\)\)\)\]\s*const WEBVIEW2_ENVIRONMENT_OVERRIDES: \[&str; 7\] = \[([\s\S]*?)\];/)
  assert.ok(block, 'the WebView2 override list changed shape')
  for (const variable of [
    'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS',
    'WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER',
    'WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER',
    'WEBVIEW2_USER_DATA_FOLDER',
    'WEBVIEW2_BROWSER_EXECUTABLE_FOLDER',
    'WEBVIEW2_RELEASE_CHANNELS',
    'WEBVIEW2_CHANNEL_SEARCH_KIND',
  ]) {
    assert.match(block[1], new RegExp(`"${variable}"`), `${variable} is not removed before WebView2 starts`)
  }
  assert.match(
    rust,
    /#\[cfg\(all\(windows, not\(debug_assertions\)\)\)\]\s*fn prepare_release_webview_environment\(\) \{\s*for variable in WEBVIEW2_ENVIRONMENT_OVERRIDES \{\s*std::env::remove_var\(variable\);/,
    'the Windows release preparation does not remove the overrides',
  )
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

test('every webview navigation goes through the app origin guard', () => {
  const guard = read('src-tauri', 'src', 'adapters', 'platform', 'navigation_guard.rs').split('#[cfg(test)]\nmod tests')[0]
  const lib = read('src-tauri', 'src', 'lib.rs')
  const platform = read('src-tauri', 'src', 'adapters', 'platform', 'mod.rs')
  assert.match(platform, /pub\(crate\) mod navigation_guard;/)
  const single = lib.indexOf('tauri_plugin_single_instance::init')
  const registration = lib.indexOf('.plugin(adapters::platform::navigation_guard::plugin())')
  const builder = Math.max(
    lib.indexOf('.build(tauri::generate_context!())'),
    lib.indexOf('.build(context)'),
  )
  assert.ok(single >= 0 && registration > single && builder > registration, 'the guard is not registered on the application builder')
  assert.match(guard, /\.on_navigation\(\|webview, url\|/)
  assert.match(guard, /if windows \{\s*\("http", "tauri\.localhost"\)\s*\} else \{\s*\("tauri", "localhost"\)\s*\}/)
  assert.match(guard, /has_origin\(url, scheme, host, None\)/)
  assert.match(guard, /url\.username\(\)\.is_empty\(\)/)
  assert.match(guard, /url\.password\(\)\.is_none\(\)/)
  assert.match(guard, /if cfg!\(debug_assertions\) \{\s*webview\.config\(\)\.build\.dev_url\.as_ref\(\)\s*\} else \{\s*None\s*\}/)
  assert.match(guard, /is_app_url\(url, cfg!\(windows\), development_url\)/)
  assert.doesNotMatch(guard, /"https"|file:|localhost:\d|5173|"\*"|starts_with|contains\(/)
  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  assert.equal(config.build.devUrl, 'http://localhost:5173')
  assert.equal(config.app.windows.find((window) => window.label === 'quick-access').url, 'quick-access.html')
  assert.ok(!config.app.windows.some((window) => window.useHttpsScheme || /^[a-z]+:/.test(window.url ?? '')), 'a configured window leaves the app origin')
})

test('no webview may open a new window and the rebuilt main window denies it explicitly', () => {
  for (const path of filesMatching(/\.rs$/, join(root, 'src-tauri', 'src'))) {
    const source = readFileSync(path, 'utf8')
    const handlers = [...source.matchAll(/\.on_new_window\(([\s\S]*?)\)\s*(?:\.|;)/g)]
    for (const handler of handlers) {
      assert.match(handler[1], /NewWindowResponse::Deny/, `${relative(root, path)} lets a webview open a window`)
      assert.doesNotMatch(handler[1], /NewWindowResponse::(Allow|Create)/)
    }
  }
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  assert.match(shell, /\.on_new_window\(\|_, _\| NewWindowResponse::Deny\)\s*\.build\(\)/)
  assert.equal([...shell.matchAll(/WebviewWindowBuilder::new/g)].length, 1)
})

test('every window is built in code so each one gets the new window handler', () => {
  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  assert.deepEqual(config.app.windows.map((window) => window.label).sort(), ['main', 'quick-access'])
  for (const window of config.app.windows) {
    assert.equal(window.create, false, `${window.label} is created by Tauri before a handler can be attached`)
  }
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const quick = shell.split('fn ensure_quick_access_window')[1]?.split('\nfn ')[0] ?? ''
  assert.match(quick, /WebviewWindowBuilder::from_config\(/, 'the quick access window is built from its configuration')
  assert.match(quick, /\.on_new_window\(\|_, _\| NewWindowResponse::Deny\)\s*\.build\(\)/, 'the quick access window denies new windows')
})

test('the quick access window gets its own webview data directory and the main window keeps the default', () => {
  const shell = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs')
  const quick = shell.split('fn ensure_quick_access_window')[1]?.split('\nfn ')[0] ?? ''
  const main = shell.split('fn ensure_main_window')[1]?.split('fn ensure_quick_access_window')[0] ?? ''
  assert.match(quick, /app\s*\.path\(\)\s*\.app_local_data_dir\(\)/, 'the quick access data directory is not under the app local data directory')
  assert.match(quick, /\.join\("quick-access-webview"\)/, 'the quick access data directory is not named quick-access-webview')
  assert.match(quick, /\.data_directory\(/, 'the quick access builder does not set a data directory')
  assert.doesNotMatch(main, /\.data_directory\(/, 'the main builder overrides the default data directory')
  assert.doesNotMatch(read('src-tauri', 'tauri.conf.json'), /"dataDirectory"/, 'a configured window sets dataDirectory against the generic local data directory')
})

test('vault key material is drawn from the system random source', () => {
  const util = read('src-tauri', 'sesame-core', 'src', 'util.rs')
  assert.match(
    util,
    /pub fn fill_secret\(bytes: &mut \[u8\]\) -> VaultResult<\(\)> \{\s*rand::rngs::SysRng\s*\.try_fill_bytes\(bytes\)/,
    'fill_secret no longer reads from SysRng',
  )
  assert.match(
    util,
    /pub fn fill_random\(bytes: &mut \[u8\]\) \{\s*rand::rng\(\)\.fill_bytes\(bytes\)/,
    'fill_random no longer reads from the thread generator',
  )

  const secretSites = [
    ['src-tauri/sesame-core/src/api.rs', 'create_vault'],
    ['src-tauri/sesame-core/src/key_proof.rs', 'generate'],
    ['src-tauri/sesame-core/src/storage.rs', 'rotate_vault_key_with'],
    ['src-tauri/sesame-core/src/key_proof.rs', 'prepare'],
    ['src-tauri/sesame-core/src/platform/linux.rs', 'create_linux_device_key'],
    ['src-tauri/sesame-core/src/record_store.rs', 'from_payload'],
    ['src-tauri/sesame-core/src/util.rs', 'generate_recovery_kit'],
    ['src-tauri/sesame-app/src/application/sync_transfer.rs', 'rekey_without_in_state'],
    ['src-tauri/sesame-app/src/application/sync.rs', 'prepare_recovery'],
    ['src-tauri/sesame-app/src/application/sync.rs', 'prepare_key_change_in_state'],
  ]
  const offenders = []
  for (const [path, name] of secretSites) {
    const source = read(...path.split('/'))
    const start = source.indexOf(`fn ${name}(`)
    assert.ok(start >= 0, `${path} does not define ${name}`)
    const body = braceBody(source, start)
    if (!/(?:fill_secret|generate_recovery_kit)\(/.test(body)) {
      offenders.push(`${path}:${name} does not draw from the system source`)
    }
    if (/fill_random\(/.test(body)) {
      offenders.push(`${path}:${name} draws from the thread generator`)
    }
  }
  assert.deepEqual(offenders, [], `secret material sources regressed:\n  ${offenders.join('\n  ')}`)
})

test('the sync commands hand their policy to the application module', () => {
  const sync = read('src-tauri', 'src', 'commands', 'sync.rs')
  const transfer = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  const pairing = read('src-tauri', 'src', 'commands', 'sync_pairing.rs')
  const account = read('src-tauri', 'src', 'adapters', 'network', 'account_api.rs')
  const application = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  const recovery = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_recovery.rs')
  const recoveryCommands = read('src-tauri', 'src', 'commands', 'sync_transfer_recovery.rs')
  const applicationPairing = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_pairing.rs')
  const applicationJoin = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_join.rs')
  const applicationTransfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')

  const routes = [
    [sync, 'sync_status', /sync_status_in_state\(/],
    [sync, 'sync_local_status', /local_status_in_state\(/],
    [sync, 'sync_server_offers_sync', /server_offer\(/],
    [sync, 'sync_create_vault', /create_vault_in_state\(/],
    [sync, 'sync_reset_vault', /reset_vault_in_state\(/],
    [sync, 'sync_disable', /leave_vault\(/],
    [transfer, 'sync_upload_vault', /upload_vault\(/],
    [transfer, 'sync_download_vault', /download_vault\(/],
    [transfer, 'sync_take_new_key', /take_new_key_in_state\(/],
    [transfer, 'sync_conflict_details', /sync_conflict_details_in_state\(/],
    [transfer, 'sync_resolve_conflict', /resolve_conflict_in_state\(/],
    [transfer, 'sync_prepare_key_change', /prepare_key_change_in_state\(/],
    [transfer, 'sync_upgrade_device_key', /upgrade_device_key_in_state\(/],
    [transfer, 'sync_remove_device', /refuse_self_removal\(/],
    [transfer, 'sync_rotate_vault_key', /rekey_without_in_state\(/],
    [transfer, 'sync_coordinator_status', /coordinator_view\(/],
    [transfer, 'sync_now', /run_one_transfer\(/],
    [pairing, 'sync_pairing_code', /pairing_code_in_state\(&vault, &master_password\)/],
    [pairing, 'sync_cancel_pairing', /cancel_pairing\(/],
    [pairing, 'sync_approve_with_code', /approve\(/],
    [pairing, 'sync_join_with_code', /join_preflight_in_state\(/],
    [account, 'link_custom_server', /require_no_service_connection\(/],
  ]
  for (const [source, name, call] of routes) {
    assert.match(braceBody(source, source.indexOf(`fn ${name}(`)), call, `${name} does not call its application rule`)
  }
  assert.match(recoveryCommands, /list_conflict_backups_in_state\(/, 'listing recovery copies bypasses the application rule')
  assert.match(recoveryCommands, /restore_conflict_backup_in_state\(/, 'restoring a recovery copy bypasses the application rule')
  assert.match(recovery, /fn restore_conflict_backup_in_state\(/, 'the recovery copy rule is missing from the application module')
  assert.match(recovery, /fn list_conflict_backups_in_state\(/, 'the recovery copy listing rule is missing from the application module')
  assert.match(applicationPairing, /fn pairing_code_in_state\(/, 'the pairing code rule is missing from the application module')
  assert.match(braceBody(applicationPairing, applicationPairing.indexOf('fn pairing_code_in_state(')), /confirm_master_password\(/, 'a pairing code is shown without the master password')
  assert.match(braceBody(pairing, pairing.indexOf('fn confirm_on_this_device(')), /native_confirm::confirm\(/, 'adding a Sync device skips the native dialog')
  assert.match(braceBody(applicationPairing, applicationPairing.indexOf('pub async fn approve_in_state')), /confirm\(NativePrompt::for_device_pairing\([^)]*\)\)\s*\.await[\s\S]*expose_vault_key/, 'the vault key is sealed for a new device before the person confirms it')
  assert.match(application, /fn prepare_key_change_in_state\(/, 'the key change rule is missing from the application module')
  assert.match(application, /fn disable_needs_leave\(/, 'the disable decision is missing from the application module')
  assert.match(application, /fn refuse_self_removal\(/, 'the self-removal rule is missing from the application module')
  for (const [name, call] of [
    ['upload_vault', /upload_vault_in_state\(/],
    ['download_vault', /download_vault_in_state\(/],
    ['run_one_transfer', /run_one_transfer_in_state\(/],
    ['leave_vault', /leave_vault_in_state\(/],
  ]) {
    assert.match(
      braceBody(transfer, transfer.indexOf(`fn ${name}(`)),
      call,
      `${name} does not hand its policy to the application module`,
    )
  }
  for (const [name, call] of [['approve', /approve_in_state\(/]]) {
    assert.match(
      braceBody(pairing, pairing.indexOf(`fn ${name}(`)),
      call,
      `${name} does not hand its policy to the application module`,
    )
  }
  const joinCommand = braceBody(pairing, pairing.indexOf('fn sync_join_with_code('))
  assert.match(joinCommand, /join_with_code_in_state\(/, 'sync_join_with_code does not run the application join rule')
  assert.ok(
    joinCommand.indexOf('join_preflight_in_state(') < joinCommand.indexOf('connect('),
    'the master password must be checked before the service is contacted',
  )
  const disableCommand = braceBody(sync, sync.indexOf('fn sync_disable('))
  assert.match(disableCommand, /forget_sync_in_state\(/, 'turning Sync off without leaving must check the master password')
  assert.doesNotMatch(
    disableCommand.split('} else {')[1] ?? '',
    /forget_everything\(/,
    'turning Sync off without leaving forgets the keys without the master password',
  )
  const resetCommand = braceBody(sync, sync.indexOf('fn sync_reset_vault('))
  assert.match(resetCommand, /master_password/, 'sync_reset_vault takes no master password')
  assert.ok(
    resetCommand.indexOf('reset_vault_in_state(') < resetCommand.indexOf('connect('),
    'sync_reset_vault contacts the service before the master password is checked',
  )
  const resetRule = braceBody(application, application.indexOf('pub async fn reset_vault_in_state'))
  assert.ok(
    resetRule.indexOf('require_master_password_in_state(') > -1 &&
      resetRule.indexOf('require_master_password_in_state(') < resetRule.indexOf('connect()'),
    'the reset rule must check the master password before it connects',
  )
  const forgetRule = braceBody(application, application.indexOf('pub fn forget_sync_in_state('))
  assert.ok(
    forgetRule.indexOf('require_master_password_in_state(') > -1 &&
      forgetRule.indexOf('require_master_password_in_state(') < forgetRule.indexOf('forget_everything('),
    'the turn off rule must check the master password before it forgets anything',
  )
  assert.match(applicationJoin, /fn join_preflight_in_state\(/, 'the join preflight is missing from the application module')
  assert.match(applicationJoin, /verify_master_password_now_in_state\(/, 'the join preflight no longer checks the master password')
  assert.match(applicationJoin, /fn join_with_code_in_state/, 'the join rule is missing from the application module')
  assert.match(applicationJoin, /fn finish_join_transaction/, 'the join transaction is missing from the application module')
  assert.match(applicationPairing, /fn approve_in_state/, 'the approval rule is missing from the application module')
  for (const name of [
    'upload_vault_in_state',
    'download_vault_in_state',
    'take_new_key_in_state',
    'sync_conflict_details_in_state',
    'resolve_conflict_in_state',
    'rekey_without_in_state',
    'leave_vault_in_state',
    'run_one_transfer_in_state',
  ]) {
    assert.match(applicationTransfer, new RegExp(`fn ${name}[(<]`), `${name} is missing from the application module`)
  }
})

test('the browser approval commands hand their decisions to the application module', () => {
  const commands = read('src-tauri', 'src', 'commands', 'support.rs')
  const application = withoutComments(read('src-tauri', 'sesame-app', 'src', 'application', 'browser_fill.rs').split('#[cfg(test)]')[0])

  const routes = [
    ['resolve_browser_fill', /resolve_browser_fill_in_state\(/],
    ['resolve_browser_save', /resolve_browser_save_in_state\(/],
    ['resolve_browser_identity_fill', /resolve_browser_identity_fill_in_state\(/],
    ['resolve_browser_card_fill', /resolve_browser_card_fill_in_state\(/],
    ['resolve_browser_totp_fill', /resolve_browser_totp_fill_in_state\(/],
    ['resolve_browser_change', /resolve_browser_change_in_state\(/],
    ['resolve_browser_create', /resolve_browser_create_in_state\(/],
  ]
  for (const [name, call] of routes) {
    assert.match(braceBody(commands, commands.indexOf(`fn ${name}(`)), call, `${name} does not call its application rule`)
    assert.match(application, new RegExp(`fn ${name}_in_state\\(`), `${name}_in_state is missing from the application module`)
  }
  for (const name of ['resolve', 'resolve_save', 'resolve_identity', 'resolve_card', 'resolve_totp']) {
    assert.doesNotMatch(commands, new RegExp(`browser_fill::${name}\\(`), `${name} still runs in the command layer`)
  }

  const pending = withoutComments(read('src-tauri', 'sesame-app', 'src', 'application', 'pending_changes.rs'))
  for (const name of ['complete_change_in_state', 'complete_create_in_state']) {
    const body = braceBody(pending, pending.indexOf(`fn ${name}(`))
    const commit = body.indexOf('commit_payload_change(')
    for (const check of ['peer_connected()', 'vault.session_epoch() != approval.epoch', 'generate_password(']) {
      const at = body.indexOf(check)
      assert.ok(at >= 0 && at < commit, `${name} writes the vault before ${check}`)
    }
  }
  const report = braceBody(pending, pending.indexOf('fn pending_response_in_state('))
  assert.doesNotMatch(report, /payload_with_saved_login|Some\(old_password|go_back/, 'a browser report can change which password is live')

  const save = braceBody(application, application.indexOf('fn resolve_browser_save_in_state('))
  assert.match(save, /if !approved \{[\s\S]*resolve_save\(state, effects, approval_id, false\)\?;[\s\S]*return Ok\(BrowserSaveAnswer::declined\(\)\);/, 'a denied save no longer resolves the broker before returning')
  assert.match(save, /NativeAnswer::NotConfirmed => return Ok\(BrowserSaveAnswer::waiting\(\)\),/, 'a save whose dialog was not confirmed is no longer left waiting')
  assert.match(save, /ensure_save_approval_ready\(state, approval_id\)\?;/, 'a save is committed before the approval is ready')
  assert.match(save, /save_payload\(state, approval_id\)[\s\S]*ok_or\(APPROVAL_EXPIRED\)\?/, 'a save runs without the bound payload')
  for (const name of ['save_new_login', 'save_login_update']) {
    assert.match(application, new RegExp(`fn ${name}\\(`), `${name} is missing from the application module`)
  }

  const update = braceBody(application, application.indexOf('fn save_login_update('))
  assert.match(update, /payload[\s\S]*\.candidates[\s\S]*\.any\(\|candidate\| candidate\.id == \*id\)/, 'an update can target a login outside the broker candidates')
  assert.match(update, /if !verify_update_target\(&current\.entries, &payload\.origin, &target_id\)/, 'an update no longer re-verifies the saved origin under the lock')
  assert.match(application, /fn verify_update_target\(/, 'the update origin check is missing from the application module')

  assert.match(application, /fn card_supports_fields\(/, 'the card field rule is missing from the application module')
  const card = braceBody(application, application.indexOf('fn selected_card_fields('))
  assert.match(card, /for key in requested/, 'a card fill no longer releases only the requested fields')
  assert.match(application, /state\.decide\(approval_id, decision\)/, 'the approval decision is no longer consumed through the broker')
})

test('a browser approval can only be built where the broker registers it', () => {
  const replies = read('src-tauri', 'sesame-app', 'src', 'application', 'browser_replies.rs')
  const struct = replies.match(/pub struct BrowserApproval \{([\s\S]*?)\n\}/)
  assert.ok(struct, 'BrowserApproval is missing')
  assert.doesNotMatch(struct[1], /\bpub\b/, 'a BrowserApproval field is visible outside its module')
  const builds = [...replies.matchAll(/approval: BrowserApproval \{/g)].length
  const begins = [...replies.matchAll(/fill_state\.begin\(/g)].length
  assert.ok(builds > 0)
  assert.equal(builds, begins, 'an approval is built without being registered with the broker')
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

test('the command line tool releases hidden values only behind the presence check', () => {
  const requests = read('src-tauri', 'sesame-app', 'src', 'application', 'cli_requests.rs')
  assert.doesNotMatch(requests, /secret_value|visit_secrets|open_payload|(?<![a-z_])(?:copy_)?item_field_in_state\(/, 'the tool reads a hidden value around the presence check')
  assert.match(requests, /terminal_item_field_in_state\(/)
  assert.match(requests, /terminal_copy_item_field_in_state\(/)
  assert.match(requests, /let present = redact\(&mut redacted\);/, 'the tool builds visible fields from an item that still holds its secrets')
  assert.match(requests, /match &mut redacted \{/)
  assert.match(requests, /entry\.totp\.zeroize\(\);/, 'a whole-item reply can carry the one-time code seed')
  assert.match(requests, /entry\.backup_codes\.zeroize\(\);/, 'a whole-item reply can carry the backup codes')
  const reveal = read('src-tauri', 'sesame-app', 'src', 'application', 'reveal.rs')
  const shared = reveal.match(/fn item_field_in_state\([\s\S]*?\n\}/)
  assert.ok(shared, 'item_field_in_state moved')
  assert.match(
    shared[0],
    /if kind\.trim\(\) == "secure_note" \{\s*require_release_presence\(state, presence\)\?;\s*\} else \{\s*require_secret_read_presence_in_session\(state, session, presence\)\?;\s*\}\s*let item = item_in\(session, id, kind\)\?;/,
    'the desktop release reads the item before the presence check',
  )
  const field = reveal.match(/fn terminal_field\([\s\S]*?\n\}/)
  assert.ok(field, 'terminal_field moved')
  assert.match(field[0], /\) -> VaultResult<Zeroizing<String>> \{\s*presence\.require\(epoch\)\?;\s*let item = item_in\(session, id, kind\)\?;/, 'the terminal release reads the item before the presence check')
  const sessionAt = reveal.match(/pub fn with_session_at<T>\([\s\S]*?\n\}/)
  assert.ok(sessionAt, 'with_session_at moved')
  assert.match(sessionAt[0], /let session = state\s*\.session\s*\.lock\(\)[\s\S]*?if state\.session_epoch\(\) != epoch \{\s*return Err\(VAULT_CHANGED\.into\(\)\);\s*\}\s*read\(session\)/, 'the terminal release must read the session under the lock that guards the epoch check')
  for (const name of ['terminal_item_field_in_state', 'terminal_copy_item_field_in_state']) {
    const body = reveal.match(new RegExp(`pub fn ${name}\\([\\s\\S]*?\\n\\}`))
    assert.ok(body, `${name} moved`)
    assert.match(body[0], /with_session_at\(state, wanted\.epoch, \|session\| \{\s*let value = terminal_field\(/, `${name} skips the presence check`)
  }
  const browserSide = [
    read('src-tauri', 'src', 'browser_fill.rs'),
    read('src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'),
    read('src-tauri', 'sesame-app', 'src', 'application', 'browser_replies.rs'),
    ...readdirSync(join(root, 'src-tauri', 'src', 'adapters', 'platform', 'browser_host')).map((name) => read('src-tauri', 'src', 'adapters', 'platform', 'browser_host', name)),
  ]
  for (const source of browserSide) {
    assert.doesNotMatch(source, /cli_protocol|CliRequest|CliReply|serve_cli_request|cli_requests/, 'the browser side names the command line protocol')
  }
  const tool = [read('src-tauri', 'sesame-app', 'src', 'cli_protocol.rs'), requests]
  for (const source of tool) {
    assert.doesNotMatch(source, /BrowserRequest|BrowserResponse|browser_replies/, 'the command line side names the browser protocol')
  }
})

test('the terminal verbs answer before the desktop starts and never touch the window', () => {
  const main = read('src-tauri', 'src', 'main.rs')
  assert.match(main, /fn main\(\) \{\s*if let Some\(code\) = sesame_lib::run_terminal_command\(\) \{\s*std::process::exit\(code\);\s*\}\s*sesame_lib::run\(\)\s*\}/, 'a handled terminal command does not exit before the desktop starts')
  const client = read('src-tauri', 'src', 'terminal_client.rs')
  const verbs = client.match(/const VERBS: \[&str; \d+\] = \[([^\]]*)\]/)
  assert.ok(verbs, 'the terminal verbs moved')
  assert.deepEqual([...verbs[1].matchAll(/"([^"]+)"/g)].map((match) => match[1]), ['list', 'get', 'totp', 'help', '--help', '-h', '--version', '-V'])
  assert.doesNotMatch(client, /tauri::|AppHandle|webview_sandbox|crash_protection/, 'the terminal client loads desktop parts')
  const lib = read('src-tauri', 'src', 'lib.rs')
  const linux = lib.match(/pub fn run_terminal_command\(\) -> Option<i32> \{([\s\S]*?)\n\}/)
  assert.ok(linux, 'the Linux terminal dispatch moved')
  assert.doesNotMatch(linux[1], /crash_protection|harden_process/, 'a non-dumpable tool hides its executable from the desktop peer check')
})

test('no native messaging message type can reach the Activity record', () => {
  const pipe = read('src-tauri', 'src', 'browser_fill.rs')
  const dispatch = pipe.match(/match request\.message_type\.as_str\(\) \{([\s\S]*?)\n {4}\};/)
  assert.ok(dispatch, 'the browser message dispatch moved')
  assert.deepEqual(
    [...dispatch[1].matchAll(/"([a-z]+)" =>/g)].map((match) => match[1]),
    ['capabilities', 'activate', 'fill', 'save', 'identity', 'card', 'totp', 'change', 'create', 'pending'],
  )
  const protocol = read('src-tauri', 'sesame-app', 'src', 'browser_protocol.rs')
  const response = protocol.match(/pub struct BrowserResponse \{([\s\S]*?)\n\}/)
  assert.ok(response, 'the browser response type moved')
  assert.deepEqual(
    [...response[1].matchAll(/pub ([a-z_]+):/g)].map((match) => match[1]),
    ['version', 'message_type', 'request_id', 'installed', 'desktop_available', 'locked', 'fill_available', 'opened', 'username', 'password', 'match_kind', 'reason', 'message', 'lookalike', 'saved', 'identity', 'card', 'code', 'remaining_seconds', 'current_password', 'new_password', 'handle', 'state'],
  )
  const browserSide = [
    protocol,
    ...readdirSync(join(root, 'src-tauri', 'src', 'adapters', 'platform', 'browser_host')).map((name) => read('src-tauri', 'src', 'adapters', 'platform', 'browser_host', name)),
    ...readdirSync(join(root, 'src-tauri', 'src', 'adapters', 'platform', 'browser_pipe')).map((name) => read('src-tauri', 'src', 'adapters', 'platform', 'browser_pipe', name)),
    read('src-tauri', 'src', 'bin', 'sesame-browser-host.rs'),
  ]
  for (const source of browserSide) assert.doesNotMatch(source, /release_record|ReleaseRecord/, 'the browser side of the pipe names the record')
  const replies = read('src-tauri', 'sesame-app', 'src', 'application', 'browser_replies.rs')
  for (const source of [pipe, replies]) {
    assert.doesNotMatch(source, /release_record_page_in_state|\.entries\(&|\.clear\(&|set_retention_days/, 'a browser request reads or changes the record')
  }
})

function svelteFiles(directory) {
  return readdirSync(join(root, directory), { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name)
    if (entry.isDirectory()) return svelteFiles(path)
    return entry.name.endsWith('.svelte') ? [path] : []
  })
}

function closingBrace(source, start) {
  let depth = 0
  for (let index = start; index < source.length; index += 1) {
    if (source[index] === '{') depth += 1
    else if (source[index] === '}' && --depth === 0) return index
  }
  return source.length
}

function textInterpolations(source) {
  const markup = source.replace(/<script[\s\S]*?<\/script>/g, '').replace(/<style[\s\S]*?<\/style>/g, '')
  const found = []
  let inTag = false
  let quote = null
  for (let index = 0; index < markup.length; index += 1) {
    const character = markup[index]
    if (!inTag) {
      if (character === '<' && /[A-Za-z/!]/.test(markup[index + 1] ?? '')) inTag = true
      else if (character === '{') {
        const end = closingBrace(markup, index)
        const expression = markup.slice(index + 1, end).trim()
        if (!/^[#/:@]/.test(expression)) found.push(expression)
        index = end
      }
    } else if (quote) {
      if (character === quote) quote = null
    } else if (character === '"' || character === "'") quote = character
    else if (character === '{') index = closingBrace(markup, index)
    else if (character === '>') inTag = false
  }
  return found
}

const TEXT_ATTRIBUTES = /^(title|aria-label|aria-description|aria-roledescription|aria-valuetext|aria-placeholder|alt|placeholder)$/

function expressionPieces(expression) {
  const pieces = []
  let outside = ''
  for (let index = 0; index < expression.length; index += 1) {
    const character = expression[index]
    if (character === '`') {
      let end = index + 1
      while (end < expression.length && expression[end] !== '`') {
        if (expression[end] === '\\') end += 1
        else if (expression[end] === '$' && expression[end + 1] === '{') {
          const close = closingBrace(expression, end + 1)
          pieces.push(...expressionPieces(expression.slice(end + 2, close)))
          end = close
        }
        end += 1
      }
      index = end
    } else if (character === "'" || character === '"') {
      let end = index + 1
      while (end < expression.length && expression[end] !== character) end += expression[end] === '\\' ? 2 : 1
      index = end
    } else outside += character
  }
  if (outside.trim()) pieces.push(outside.trim())
  return pieces
}

function attributeInterpolations(source) {
  const markup = source.replace(/<script[\s\S]*?<\/script>/g, '').replace(/<style[\s\S]*?<\/style>/g, '')
  const found = []
  const tags = /<[a-z][a-z0-9-]*\b/g
  while (tags.exec(markup)) {
    let index = tags.lastIndex
    while (index < markup.length && markup[index] !== '>') {
      const attribute = /^\s+([A-Za-z][\w:-]*)=/.exec(markup.slice(index))
      if (attribute) {
        const name = attribute[1]
        index += attribute[0].length
        const opener = markup[index]
        let expressions = []
        if (opener === '{') {
          const end = closingBrace(markup, index)
          expressions = [markup.slice(index + 1, end)]
          index = end + 1
        } else if (opener === '"' || opener === "'") {
          const end = markup.indexOf(opener, index + 1)
          const value = markup.slice(index + 1, end)
          for (let at = value.indexOf('{'); at >= 0; at = value.indexOf('{', at + 1)) {
            const close = closingBrace(value, at)
            expressions.push(value.slice(at + 1, close))
            at = close
          }
          index = end + 1
        }
        if (TEXT_ATTRIBUTES.test(name)) for (const expression of expressions) found.push(...expressionPieces(expression.trim()).map((piece) => `${name}: ${piece}`))
      } else if (markup[index] === '{') index = closingBrace(markup, index) + 1
      else if (markup[index] === '"' || markup[index] === "'") index = markup.indexOf(markup[index], index + 1) + 1
      else index += 1
    }
    tags.lastIndex = index
  }
  return found
}

const VAULT_WORDS = /\b(title|username|email|site|subtitle|folder|folderName|initials|notes|filename|brand|label|value|name|tag|url|urls|recoveryEmail|recoveryPhone|detail|savedOrigin|deviceLabel|deviceName|origin|revealedPassword|revealed|groupTitle|titleFor|shown|shownValue|displayInitials|listHeading|collectionHeading|bulkFolderLabel|fullName|ssid|cardholderName|selectedLabel)\b/
const VAULT_HELPERS = /\b(vaultText|isolatedVaultText|noteText|shownText)\(/g

function withoutHelperCalls(expression) {
  let rest = expression
  for (let match = VAULT_HELPERS.exec(rest); match; match = VAULT_HELPERS.exec(rest)) {
    let depth = 0
    let end = match.index + match[0].length - 1
    for (; end < rest.length; end += 1) {
      if (rest[end] === '(') depth += 1
      else if (rest[end] === ')' && --depth === 0) break
    }
    rest = `${rest.slice(0, match.index)}${rest.slice(end + 1)}`
    VAULT_HELPERS.lastIndex = 0
  }
  VAULT_HELPERS.lastIndex = 0
  return rest
}

function unprotectedVaultValue(expression) {
  return expressionPieces(expression).some((piece) => VAULT_WORDS.test(withoutHelperCalls(piece)))
}
const NOT_FROM_THE_VAULT = {
  'src/lib/ui/AccountSettings.svelte': ['plan.title', 'plan.detail', 'action.label'],
  'src/lib/ui/BackupDrillModal.svelte': ['formatCopy?.label', 'formatCopy?.detail', 'verifiedCopy?.label'],
  'src/lib/ui/CardEditor.svelte': ['network.name', 'network?.name'],
  'src/lib/ui/CheckupView.svelte': ['finding.title'],
  'src/lib/ui/ConfirmMergeModal.svelte': ["revealed?.entryId === option.entryId ? 'Hide' : 'Show'"],
  'src/lib/ui/CustomServerSetting.svelte': ['inspection.name'],
  'src/lib/ui/DuplicateReview.svelte': ['groupTitle(group)', 'groupTitle(activeGroup)', 'displayInitials(entry)'],
  'src/lib/ui/FolderManagerModal.svelte': ['count(folder)', "count(folder) === 1 ? 'login' : 'logins'"],
  'src/lib/ui/FolderNameModal.svelte': ['title', "working ? 'Saving…' : 'Save folder'"],
  'src/lib/ui/GeneralSettings.svelte': ['shortcut.label'],
  'src/lib/ui/ImportAccountingList.svelte': ['group.label', 'reason.label'],
  'src/lib/ui/ImportModal.svelte': ['importSources.find((source) => source.value === $imports.source)?.label', 'source.label'],
  'src/lib/ui/ItemDetail.svelte': ["detail.favourite ? '★' : '☆'", "detail.locked ? 'Opening this note asks for your master password.' : 'This note shows whenever Sesame is unlocked.'", "detail.locked ? 'Remove the lock' : 'Lock with master password'"],
  'src/lib/ui/ItemFilterMenu.svelte': ['folderCount(folder.id)', 'tagCount(tag)'],
  'src/lib/ui/NeverSaveSitesSetting.svelte': ["$neverSaveSites?.length ? `${$neverSaveSites.length} ${$neverSaveSites.length === 1 ? 'site' : 'sites'}` : 'No sites'", "working === origin ? 'Removing…' : 'Remove'"],
  'src/lib/ui/PassphraseGeneratorView.svelte': ['item.label'],
  'src/lib/ui/PasswordStrengthView.svelte': ['label'],
  'src/lib/ui/QuickAccessView.svelte': ["primaryAction(item)?.label ?? 'No action'", "action.label.replace(/^Copy /, '')"],
  'src/lib/ui/ReleaseRecordRows.svelte': ['entrySentence(entry, titleFor)'],
  'src/lib/ui/ReleaseRecordView.svelte': ['itemTitle($activityItemFilter, titleFor)', 'day.label'],
  'src/lib/ui/RestoreModal.svelte': ['formatCopy.label', 'formatCopy.detail'],
  'src/lib/ui/SecretText.svelte': ['value'],
  'src/lib/ui/SettingsView.svelte': ['item.label'],
  'src/lib/ui/Sidebar.svelte': ['group.label', 'item.label'],
  'src/lib/ui/TerminalAccessSetting.svelte': ['allowedRequestWords(request.command, request.field, titleFor(request.itemId), request.itemKind)'],
  'src/lib/ui/TerminalApprovalModal.svelte': ["request.candidates.length > 1 ? 'None of the items with this name has a' : 'The item below has no'", "candidate.fieldHidden ? ', a hidden value' : ''"],
  'src/lib/ui/Toast.svelte': ['notice.title', 'notice.action.label'],
  'src/lib/ui/ToolsView.svelte': ['item.value', 'item.label'],
  'src/lib/ui/VaultView.svelte': ['issueKindLabels[activeIssue].title', "loginCard.matchRule === 'site' ? 'Whole site. Sesame also offers this login on other addresses under the same site, and says so before it fills.' : 'Never fill. Sesame does not offer this login in the browser.'"],
  'src/lib/ui/ViewHeader.svelte': ['title'],
  'src/lib/ui/WorkspaceShell.svelte': ['title'],
}

const NOT_FROM_THE_VAULT_IN_ATTRIBUTES = {
  'src/lib/Icon.svelte': ['aria-label: label'],
  'src/lib/ui/CheckupView.svelte': ['aria-label: finding.title'],
  'src/lib/ui/ConfirmMergeModal.svelte': ['aria-label: revealed?.entryId === option.entryId ?  :'],
  'src/lib/ui/ItemDetail.svelte': ['aria-label: detail.favourite ?  :'],
  'src/lib/ui/LoginFieldsPanel.svelte': ['aria-label: shown ?  :', 'title: shown ?  :'],
  'src/lib/ui/PanelResizer.svelte': ['aria-label: label'],
  'src/lib/ui/PasswordStrengthView.svelte': ['aria-label: revealed ?  :', 'title: revealed ?  :'],
  'src/lib/ui/PendingChangesNotice.svelte': ['aria-label: label'],
  'src/lib/ui/QuickAccessView.svelte': ['aria-label: action.label', 'title: action.label'],
  'src/lib/ui/SelectMenu.svelte': ['aria-label: label', 'aria-label: selectedLabel ?  : label'],
  'src/lib/ui/Sidebar.svelte': ['aria-label: item.label', 'title: item.label', 'aria-label: attentionViews.includes(item.id) ?  : item.label'],
}

test('every value from the vault that a component draws goes through the direction helper', () => {
  const unprotected = []
  for (const file of svelteFiles('src')) {
    const allowed = NOT_FROM_THE_VAULT[file.split('\\').join('/')] ?? []
    for (const expression of textInterpolations(read(file))) {
      if (unprotectedVaultValue(expression) && !allowed.includes(expression)) unprotected.push(`${file}: {${expression}}`)
    }
  }
  assert.deepEqual(unprotected, [], 'a component draws a vault value without vaultText, noteText or SecretText')
  const unprotectedAttributes = []
  for (const file of svelteFiles('src')) {
    const allowed = NOT_FROM_THE_VAULT_IN_ATTRIBUTES[file.split('\\').join('/')] ?? []
    for (const piece of attributeInterpolations(read(file))) {
      const expression = piece.slice(piece.indexOf(': ') + 2)
      if (unprotectedVaultValue(expression) && !allowed.includes(piece)) unprotectedAttributes.push(`${file}: ${piece}`)
    }
  }
  assert.deepEqual(unprotectedAttributes, [], 'a tooltip, label or placeholder carries a vault value without vaultText')
  const planted = attributeInterpolations('<button title={`Copy ${field.label}`} aria-label="Remove {folder.name}" placeholder={vaultText(entry.title)}></button>')
  assert.deepEqual(planted, ['title: field.label', 'aria-label: folder.name', 'placeholder: vaultText(entry.title)'], 'the attribute check no longer reads every attribute form')
  const mixed = attributeInterpolations('<span title={vaultText(entry.title) + folder.name} aria-label={`${vaultText(entry.title)} in ${vaultText(folder.name)}`} placeholder={vaultText(isolatedVaultText(entry.title))}></span>')
  assert.deepEqual(mixed.filter((piece) => unprotectedVaultValue(piece.slice(piece.indexOf(': ') + 2))), ['title: vaultText(entry.title) + folder.name'], 'one protected operand hides an unprotected one in the same attribute')
  assert.equal(unprotectedVaultValue('vaultText(entry.title) || folder.name'), true, 'one protected operand hides an unprotected one in the same text')
  const secret = read('src', 'lib', 'ui', 'SecretText.svelte')
  assert.match(secret, /<bdi>\{value\}<\/bdi>/, 'a revealed secret is not isolated or is altered')
  assert.match(secret, /hasHiddenCharacters\(value\)/, 'a revealed secret with a hidden character is not called out')
})

test('every approval that can open the native dialog runs off the window thread', () => {
  const support = read('src-tauri', 'src', 'commands', 'support.rs')
  for (const name of ['fill', 'save', 'identity_fill', 'card_fill', 'totp_fill', 'change', 'create']) {
    assert.match(support, new RegExp(`pub async fn resolve_browser_${name}\\([\\s\\S]*?off_window_thread\\(`), `resolve_browser_${name}`)
  }
  const terminal = read('src-tauri', 'src', 'commands', 'terminal.rs')
  assert.match(terminal, /pub async fn resolve_terminal_request\([\s\S]*?off_window_thread\(/)
  assert.match(braceBody(terminal, terminal.indexOf('pub async fn resolve_terminal_request(')), /resolve_terminal_request_in_state\(/, 'the terminal command decides outside the application module')
  const cli = withoutComments(read('src-tauri', 'sesame-app', 'src', 'application', 'cli_requests.rs'))
  const resolve = braceBody(cli, cli.indexOf('pub fn resolve_terminal_request_in_state('))
  assert.match(resolve, /confirm_natively\([\s\S]*\) && claim\.confirm\(\)/, 'a terminal allow is sent without the native dialog')
  assert.match(resolve, /if !last_prompt && approvals\.is_open\(&approval_id\) \{\s*return Ok\(ApprovalAnswer::Waiting\);/, 'a terminal request whose dialog was closed is no longer left waiting')
  const dialog = read('src-tauri', 'src', 'adapters', 'platform', 'native_confirm.rs')
  assert.match(dialog, /gtk_dialog_set_default_response\(dialog, GTK_RESPONSE_CANCEL\)/)
  assert.match(dialog, /MB_DEFBUTTON2/)
  assert.match(dialog, /c"%s"\.as_ptr\(\)/)
})

test('every Sync command that signs checks the unlocked session before it connects', () => {
  const sources = {
    sync: read('src-tauri', 'src', 'commands', 'sync.rs'),
    transfer: read('src-tauri', 'src', 'commands', 'sync_transfer.rs'),
    pairing: read('src-tauri', 'src', 'commands', 'sync_pairing.rs'),
  }
  const commands = [
    ['sync', 'sync_create_vault'],
    ['transfer', 'upload_vault'],
    ['transfer', 'download_vault'],
    ['transfer', 'sync_take_new_key'],
    ['transfer', 'sync_remove_device'],
    ['transfer', 'sync_rotate_vault_key'],
    ['transfer', 'sync_upgrade_device_key'],
    ['transfer', 'leave_vault'],
    ['transfer', 'sync_resolve_conflict'],
    ['transfer', 'run_one_transfer'],
    ['pairing', 'approve'],
    ['pairing', 'sync_join_with_code'],
  ]
  for (const [file, name] of commands) {
    const source = sources[file]
    const start = source.indexOf(`fn ${name}(`)
    assert.ok(start >= 0, `${name} is missing`)
    const body = braceBody(source, start)
    const connect = body.indexOf('connect(')
    assert.ok(connect >= 0, `${name} no longer connects`)
    const checks = ['require_unlocked(', 'this_identity(', 'join_preflight_in_state(', 'reset_vault_in_state(']
      .map((check) => body.indexOf(check))
      .filter((index) => index >= 0)
    assert.ok(checks.length > 0 && Math.min(...checks) < connect, `${name} connects before it checks the unlocked session`)
  }
  const application = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  const identity = braceBody(application, application.indexOf('pub fn this_identity_for('))
  assert.match(identity, /expose_vault_key\(\|key\| crate::sync::identity::load_sealed\(/, 'the device keys load without the vault key')
  const lifecycle = read('src-tauri', 'sesame-app', 'src', 'application', 'lifecycle.rs')
  assert.match(lifecycle, /seal_device_files_for\(&unlocked\)/, 'an unlock no longer seals older device files')
})

test('linking and disconnecting an account check the master password before anything else', () => {
  const account = read('src-tauri', 'src', 'adapters', 'network', 'account_api.rs')
  for (const name of ['link_desktop_service', 'link_custom_server', 'disconnect_service']) {
    const start = account.indexOf(`pub async fn ${name}(`)
    assert.ok(start > -1, `${name} is missing`)
    assert.match(account.slice(start, account.indexOf('{', start)), /master_password: String/, `${name} takes no master password`)
    const body = braceBody(account, start)
    const gate = body.indexOf('require_master_password_in_state(')
    assert.ok(gate > -1, `${name} does not check the master password`)
    for (const later of ['.await', 'read_service_connection(', 'remove_service_connection(', 'parse_custom_input(', 'validated_link_code(']) {
      const at = body.indexOf(later)
      assert.ok(at < 0 || gate < at, `${name} reaches ${later} before the master password is checked`)
    }
  }
})
