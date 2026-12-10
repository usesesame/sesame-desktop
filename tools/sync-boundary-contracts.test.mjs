import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

// Split from the former monorepo cross-repo suite. The Go-side assertions live
// in sesame-server; these read only files this repository owns.

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')
const fn = (source, name) => {
  const found = source.match(new RegExp(`\\n(?:pub(?:\\(crate\\))? )?(?:async )?fn ${name}[<(][\\s\\S]*?\\n}\\n`))
  assert.ok(found, `${name} is no longer a single function this test can read`)
  return found[0]
}

test('the shared Sync fixtures name a server commit and match their recorded hashes', () => {
  const directory = ['src-tauri', 'contracts', 'sync', 'v3']
  const source = JSON.parse(read(...directory, 'source.json'))
  assert.equal(source.sourceRepository, 'usesesame/sesame-server')
  assert.match(source.sourceCommit, /^[0-9a-f]{40}$/)
  assert.deepEqual(Object.keys(source.files).sort(), ['v3-fixture.json', 'wire-fixture.json'])
  for (const [file, digest] of Object.entries(source.files)) {
    assert.equal(createHash('sha256').update(read(...directory, file)).digest('hex'), digest)
    assert.equal(source.sourcePaths[file], `internal/${file === 'v3-fixture.json' ? 'syncproto' : 'syncv3http'}/testdata/${file}`)
  }
})

function sourceFiles(dir, pattern) {
  return readdirSync(join(root, dir)).flatMap((name) => {
    const relative = join(dir, name)
    if (statSync(join(root, relative)).isDirectory()) return sourceFiles(relative, pattern)
    return pattern.test(name) ? [relative] : []
  })
}

test('Sync is off by default: a device that never turned it on contacts nothing', () => {
  const commands = read('src-tauri', 'src', 'commands', 'sync.rs')
  const application = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  const status = commands.match(/pub async fn sync_status\([\s\S]*?\n\}\n/)
  assert.ok(status, 'sync_status is no longer a single function this test can read')
  const offline = status[0].indexOf('sync_status_needs_service(')
  const connect = status[0].indexOf('connect(')
  assert.ok(offline !== -1 && connect !== -1 && offline < connect, 'sync_status must decide a never enrolled device is off before it connects')
  assert.match(application, /fn never_turned_on\(has_state: bool, has_identity: bool\) -> bool \{\s*!has_state && !has_identity\s*\}/)

  const transfer = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  const coordinatorStatus = transfer.match(/pub async fn sync_coordinator_status\([\s\S]*?\n\}\n/)
  assert.ok(coordinatorStatus && !coordinatorStatus[0].includes('SyncClient'), 'reading the coordinator status must not touch the network')

  const controller = read('src', 'lib', 'controllers', 'sync-controller.ts')
  const auto = controller.match(/async autoSync\(\) \{[\s\S]*?\n {4}\},/)
  assert.ok(auto, 'autoSync is no longer a single function this test can read')
  assert.match(auto[0], /current\.state !== 'approved'/, 'automatic sync runs on a device that is not an approved member')
})

test('Sync commands are registered once and permitted by the main window only', () => {
  const lib = read('src-tauri', 'src', 'lib.rs')
  const shared = lib.match(/macro_rules! sesame_invoke_handler \{[\s\S]*?\n\}/)
  assert.ok(shared, 'the shared invoke handler list is no longer a single macro this test can read')
  const registered = [...shared[0].matchAll(/commands::sync[a-z_]*::(sync_[a-z_]+)/g)].map((match) => match[1])
  assert.equal(registered.length, 26, 'the registered Sync command list changed')
  assert.equal(new Set(registered).size, registered.length, 'a Sync command is registered twice')
  assert.doesNotMatch(lib.replace(shared[0], ''), /commands::sync/, 'a Sync command is registered outside the shared list')
  const permissions = read('src-tauri', 'permissions', 'desktop.toml')
  const block = permissions.split('[[permission]]').find((item) => item.includes('identifier = "sync"'))
  assert.ok(block, 'the sync permission is gone')
  assert.deepEqual([...block.matchAll(/"(sync_[a-z_]+)"/g)].map((match) => match[1]).sort(), [...registered].sort())
  const main = JSON.parse(read('src-tauri', 'capabilities', 'default.json'))
  assert.ok(main.permissions.includes('sync'), 'the main window no longer holds the sync permission')
})

test('a stored fork and a locked vault stop the Sync commands before they connect', () => {
  const commands = read('src-tauri', 'src', 'commands', 'sync.rs')
  const transfer = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  const body = (source, name) => {
    const found = source.match(new RegExp(`(?:pub )?async fn ${name}\\([\\s\\S]*?\\n\\}\\n`))
    assert.ok(found, `${name} is no longer a single function this test can read`)
    return found[0]
  }
  const before = (source, name, gate) => {
    const text = body(source, name)
    const at = text.indexOf(gate)
    const connect = text.indexOf('connect(')
    assert.ok(at !== -1 && connect !== -1 && at < connect, `${name} must call ${gate} before it connects`)
  }
  for (const name of ['upload_vault', 'download_vault', 'sync_conflict_details', 'sync_resolve_conflict', 'sync_remove_device', 'sync_rotate_vault_key', 'sync_upgrade_device_key', 'sync_take_new_key']) {
    before(transfer, name, 'require_no_fork_alarm()')
  }
  before(read('src-tauri', 'src', 'commands', 'sync_pairing.rs'), 'approve', 'require_no_fork_alarm()')
  before(transfer, 'sync_conflict_details', 'require_unlocked(')
  before(commands, 'sync_status', 'require_unlocked(')
  const offer = body(commands, 'sync_server_offers_sync')
  assert.ok(offer.indexOf('require_unlocked(') < offer.indexOf('server_offer('), 'sync_server_offers_sync must ask nothing while locked')
  assert.ok(offer.includes('require_unlocked('), 'sync_server_offers_sync no longer checks the lock')
  const now = body(transfer, 'sync_now')
  assert.ok(now.indexOf('hold_stored_fork(') !== -1 && now.indexOf('hold_stored_fork(') < now.indexOf('coordinator.begin()'), 'sync_now must restore a stored fork before it starts a run')
  assert.match(body(transfer, 'sync_coordinator_status'), /hold_stored_fork\(/, 'the coordinator status must show a stored fork after a restart')
  const again = body(transfer, 'sync_check_fork_again')
  assert.match(again, /clear_fork_alarm_in_state\(/, 'checking again must run the application rule that asks for the master password')
  assert.match(again, /clear_fork_alarm_in_state\(\s*&state,\s*&store,\s*&coordinator,/, 'checking again must clear the halt through the coordinator that removes the stored alarm')
  assert.doesNotMatch(again, /coordinator\.clear_fork\(\)/, 'clearing the halt apart from the stored alarm lets a status read halt Sync again with no alarm')
  const application = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  assert.match(fn(application, 'clear_fork_alarm_in_state'), /require_master_password_in_state\([\s\S]*?coordinator\.clear_fork_after\(\|\| store\.forget_fork_alarm\(\)\)/, 'the stored alarm must be removed under the coordinator lock after the master password is checked')
  assert.match(fn(read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs'), 'hold_stored_fork'), /coordinator\.hold_fork_when\(\|\| store\.fork_alarm\(\)\.is_some\(\)\)/, 'the stored alarm must be read under the coordinator lock')
  assert.match(application, /if view\.alarm\.is_none\(\) \{\n\s*view\.alarm = store\.fork_alarm\(\);/, 'the status view no longer shows a stored fork')
  assert.match(application, /store\.save_state_over\(&local, &next\)\?;/, 'the status view must not write a copy of the Sync state read before a newer save')
  const appTransfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  assert.match(appTransfer.match(/\nfn persist\([\s\S]*?\n}\n/)?.[0] ?? '', /store\.save_state_over\(&read, &state\)\?;/, 'persisting the device list must not write a copy of the Sync state read before a newer save')
  assert.equal((body(appTransfer, 'reconcile_pending_upload_in_state').match(/save_state_over\(&local, &next\)/g) ?? []).length, 2, 'settling a pending upload must not write a copy of the Sync state read before a newer save')
})

test('the Sync client never hands key material to the webview', () => {
  for (const file of sourceFiles(join('src-tauri', 'src', 'commands'), /\.rs$/)) {
    const whole = read(file)
    const testModule = whole.indexOf('#[cfg(test)]')
    const source = testModule === -1 ? whole : whole.slice(0, testModule)

    assert.ok(
      !whole.includes('#[tauri::command]') || source.includes('#[tauri::command]'),
      `${file}: every command sits below #[cfg(test)], so this check reads nothing`,
    )

    for (const forbidden of ['secret_bytes', 'signing_key(', 'encryption_keypair(', 'to_bytes()']) {
      assert.ok(
        !source.includes(forbidden),
        `${file} calls ${forbidden}: key material must not cross the IPC boundary`,
      )
    }
  }
})

test('signing and key agreement use separate keys', () => {
  const identity = read('src-tauri', 'sesame-sync', 'src', 'identity.rs')
  assert.match(identity, /signing:\s*SigningKey/)
  assert.match(identity, /encryption:\s*EncryptionKeypair/)
})

test('the Settings screen shows the Sync panel and the storage row, and says no review has happened', () => {
  const syncTab = read('src', 'lib', 'ui', 'SyncSettings.svelte')
  const dataTab = read('src', 'lib', 'ui', 'DataSettings.svelte')
  assert.match(syncTab, /<SyncPanel\s*\/>/, 'Settings no longer renders the Sync panel')
  assert.match(dataTab, /<SyncVaultStorageRow\s*\/>/, 'Settings no longer renders the storage row')
  for (const source of [read('src', 'lib', 'ui', 'SettingsView.svelte'), syncTab, dataTab]) {
    assert.doesNotMatch(source, /SYNC_PREVIEW_AVAILABLE|syncStatusUrl/, 'Settings still reads the old preview gate')
  }
  const panel = read('src', 'lib', 'ui', 'SyncPanel.svelte')
  assert.match(panel, /Not independently reviewed/)
  assert.match(panel, /has not had an independent security review/)
  const meta = read('src', 'lib', 'app-meta.ts')
  assert.doesNotMatch(meta, /SYNC_PREVIEW_AVAILABLE|VITE_SESAME_SYNC_PREVIEW/, 'the preview flag is still defined')
})

test('the Sync conflict screen never preselects a side', () => {
  const conflict = read('src', 'lib', 'ui', 'SyncConflictModal.svelte')
  assert.match(
    conflict,
    /let choice: 'this' \| 'other' \| '' = ''/,
    'the conflict choice must start empty',
  )
  assert.match(
    conflict,
    /disabled=\{!choice \|\| working \|\| !detailsLoaded\}/,
    'the keep button must require a choice and real details for both sides',
  )
})

test('the Sync client no longer hides behind a build feature, and nothing of the old gate is left', () => {
  const manifest = read('src-tauri', 'Cargo.toml')
  assert.doesNotMatch(manifest, /sync-preview/, 'the sync-preview feature is still declared')
  for (const file of sourceFiles(join('src-tauri', 'src'), /\.rs$/)) {
    assert.doesNotMatch(read(file), /feature = "sync-preview"/, `${file} still gates code behind sync-preview`)
  }
  assert.ok(!existsSync(join(root, 'src-tauri', 'capabilities', 'sync-preview.json')), 'the preview capability file is still there')
  assert.ok(!existsSync(join(root, 'src-tauri', 'tauri.sync-preview.conf.json')), 'the preview configuration is still there')
  assert.deepEqual(readdirSync(join(root, 'tools')).filter((name) => name.includes('sync-preview')), [], 'a preview tool is still there')
  const scripts = JSON.parse(read('package.json')).scripts
  for (const name of Object.keys(scripts)) {
    assert.ok(!/sync:preview/.test(name), `the ${name} script is left over from the old gate`)
  }
  assert.equal(scripts['desktop:test:rust:sync'], undefined)
  assert.match(scripts['desktop:test:rust'], /cargo test --manifest-path src-tauri\/Cargo\.toml --locked$/)
  const defaultMembers = manifest.match(/^default-members = \[(.*)\]$/m)
  assert.ok(defaultMembers, 'the workspace names no default members')
  for (const crate of ['"sesame-sync"', '"sesame-app"']) {
    assert.ok(defaultMembers[1].split(', ').includes(crate), `cargo test without --workspace skips ${crate}`)
  }
  const vite = read('vite.config.ts')
  assert.doesNotMatch(vite, /SYNC_PREVIEW/)
  const module = read('src-tauri', 'sesame-app', 'src', 'sync', 'mod.rs')
  assert.match(module, /pub mod client;/)
})

test('the first run notice says Sync is off, asks for nothing, and is shown once', () => {
  const notice = read('src', 'lib', 'ui', 'SyncNotice.svelte')
  assert.match(notice, /Sesame Sync is off/)
  assert.match(notice, /has not had an independent security review/)
  assert.doesNotMatch(notice, /\b(audited|secure by|production-ready)\b/i, 'the notice claims a safety property')
  assert.doesNotMatch(notice, /invoke\(|createSyncController/, 'the notice must not talk to the Sync client')
  const app = read('src', 'App.svelte')
  assert.match(app, /<SyncNotice\b/)
  const preferences = read('src', 'lib', 'preferences.ts')
  assert.match(preferences, /syncNotice: 'sesame-sync-notice-v1'/)
})

test('both X25519 exchanges refuse a non-contributory result', () => {
  const keys = read('src-tauri', 'sesame-sync', 'src', 'keys.rs')
  assert.match(
    keys,
    /fn contributory_shared_secret\(/,
    'the shared helper that performs the check is gone',
  )
  assert.match(
    keys,
    /if !shared\.was_contributory\(\)/,
    'the exchange no longer rejects a non-contributory shared secret',
  )
  assert.doesNotMatch(
    keys,
    /diffie_hellman\([^)]*\)\s*\n?\s*\.to_bytes\(\)/,
    'an exchange converts the shared secret to bytes without checking it first',
  )
})

test('the Sync UI claims no safety property the code does not provide', () => {
  const conflict = read('src', 'lib', 'ui', 'SyncConflictModal.svelte')
  assert.doesNotMatch(
    conflict,
    /saves a local backup|nothing is lost/i,
    'the conflict screen promises a backup again. Implement it before claiming it.',
  )
})

test('the conflict screen shows both sides as they are', () => {
  const controller = read('src', 'lib', 'controllers', 'sync-controller.ts')
  assert.match(
    controller,
    /invoke<[\s\S]{0,160}?>\('sync_conflict_details'\)/,
    'the conflict screen no longer reads both sides, so the choice is made against a placeholder',
  )
  assert.match(
    controller,
    /invoke<[\s\S]{0,120}?>\('sync_resolve_conflict', \{\s*keep: choice,?\s*\}\)/,
    'a conflict is resolved by calling upload or download directly again, which writes no recovery copy',
  )
})

test('a coordinator drives Sync, and never resolves a conflict itself', () => {
  const coordinator = read('src-tauri', 'sesame-sync', 'src', 'coordinator.rs')
  for (const [required, why] of [
    ['pub fn begin(', 'nothing claims the right to run a single transfer'],
    ['follow_up', 'concurrent requests are no longer coalesced into one follow-up'],
    ['MAX_ATTEMPTS', 'retries are unbounded'],
    ['Revoked', 'a revoked device is no longer a terminal halt the loop stops on'],
    ['NotEntitled', 'an unentitled account is no longer a terminal halt'],
    ['Incompatible', 'an incompatible client is no longer a terminal halt'],
  ]) {
    assert.ok(coordinator.includes(required), why)
  }
  assert.doesNotMatch(
    coordinator,
    /sync_resolve_conflict|fn resolve_conflict|keep_this|choose_winner/,
    'the coordinator resolves conflicts by itself, which is the one decision that must stay with a person',
  )
  assert.match(
    coordinator,
    /Conflict/,
    'a conflict no longer stops the coordinator, so it would keep retrying a decision only a person can make',
  )
})

test('the local Sync state is authenticated', () => {
  const state = read('src-tauri', 'sesame-sync', 'src', 'state.rs')
  assert.match(state, /pub fn write_protected_with\(/, 'the state is written unauthenticated again')
  assert.match(
    state,
    /protector\s*\.protect\(&tag_for\(label, body\)\)/,
    'the tag is no longer device-protected',
  )
  const wrapper = read('src-tauri', 'sesame-app', 'src', 'sync', 'state.rs')
  assert.match(
    wrapper,
    /write_protected_with\(path, base, &DEVICE_PROTECTOR\)/,
    'the desktop state wrapper no longer routes through device protection',
  )
  const protection = read('src-tauri', 'sesame-app', 'src', 'sync', 'protection.rs')
  assert.match(
    protection,
    /crate::vault::platform::protect_for_device\(plaintext\)/,
    'the tag helper no longer routes through the platform device protection',
  )

  for (const file of [
    ['src-tauri', 'src', 'commands', 'sync_transfer.rs'],
    ['src-tauri', 'src', 'commands', 'sync.rs'],
    ['src-tauri', 'src', 'commands', 'sync_adopt.rs'],
    ['src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs'],
    ['src-tauri', 'sesame-app', 'src', 'application', 'sync_adopt.rs'],
    ['src-tauri', 'sesame-app', 'src', 'application', 'sync.rs'],
  ]) {
    const source = read(...file)
    for (const forbidden of ['sync::state::write(', 'sync::state::read(', 'sync::state::forget(']) {
      assert.ok(
        !source.includes(forbidden),
        `${file.join('/')} uses ${forbidden}, which skips the tag that makes the state trustworthy`,
      )
    }
  }
})


test('the Sync screens are rendered by the panel alone, and one shared controller serves the app', () => {
  const settings = read('src', 'lib', 'ui', 'SettingsView.svelte')
  const app = read('src', 'App.svelte')
  const host = read('src', 'lib', 'ui', 'SyncPanel.svelte')
  const callers = [
    ['App.svelte', app],
    ['SettingsView.svelte', settings],
    ['SyncSettings.svelte', read('src', 'lib', 'ui', 'SyncSettings.svelte')],
  ]
  for (const screen of ['SyncEnableModal', 'SyncPairingModal', 'SyncJoinModal', 'SyncConflictModal']) {
    read('src', 'lib', 'ui', `${screen}.svelte`)
    assert.match(host, new RegExp(`<${screen}\\b`), `${screen} is not rendered by SyncPanel`)
    for (const [name, source] of callers) {
      assert.ok(!source.includes(`<${screen}`), `${screen} renders directly in ${name}`)
    }
  }
  const builders = sourceFiles('src', /\.(ts|svelte)$/).filter((file) => !file.endsWith('.test.ts') && /createSyncController\(/.test(read(file)))
  assert.deepEqual(builders.map((file) => file.replaceAll('\\', '/')).sort(), ['src/lib/controllers/sync-controller.ts', 'src/lib/sync.ts'], 'more than one place builds a Sync controller, so the screens would disagree')
  for (const file of ['SyncPanel.svelte', 'SyncVaultStorageRow.svelte']) {
    assert.match(read('src', 'lib', 'ui', file), /from '\.\.\/sync'/, `${file} does not use the shared controller`)
  }
})

test('the app syncs without being asked and shows the result in the window bar', () => {
  const app = read('src', 'App.svelte')
  assert.match(app, /syncController\.startBackground\(\)/, 'nothing starts the background sync')
  assert.match(app, /syncController\.vaultChanged\(\)/, 'a change to the vault no longer triggers a sync')
  assert.match(app, /syncStatusLabel=\{syncChrome\?\.label\}/, 'the window bar no longer shows the sync status')
  assert.match(app, /vaultLabel=\{syncChrome \? 'Synced vault' : 'Local vault'\}/, 'the sidebar no longer follows the synced state')
  const controller = read('src', 'lib', 'controllers', 'sync-controller.ts')
  assert.match(controller, /sesame-sync-cache-v1/, 'the synced state is no longer cached for the first paint')
  const storage = read('src', 'lib', 'ui', 'SyncVaultStorageRow.svelte')
  assert.doesNotMatch(storage, /refresh\(\)/, 'the Data tab waits for the network before it knows the vault is synced')
})

test('the Go and Rust sides share one v3 fixture and the Rust tests read it', () => {
  const fixture = JSON.parse(read('src-tauri', 'contracts', 'sync', 'v3', 'v3-fixture.json'))
  for (const part of ['chain', 'removalChain', 'headers', 'request', 'receipt', 'keyPackage', 'brokenChains', 'brokenHeaders']) {
    assert.ok(fixture[part], `the fixture lost its ${part} vectors`)
  }
  const tests = read('src-tauri', 'sesame-sync', 'src', 'v3_contract_tests.rs')
  assert.match(tests, /contracts[\s\S]*v3[\s\S]*v3-fixture\.json/, 'the Rust tests no longer read the shared fixture')
  assert.ok(!existsSync(join(root, 'src-tauri', 'contracts', 'sync', 'v2')), 'the v2 fixtures are retired with the v2 wire format')
})

test('a device list and every header are verified from the stored chain, never from the service listing', () => {
  const refresh = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  const commands = read('src-tauri', 'src', 'commands', 'sync.rs')
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const pairing = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_pairing.rs')
  assert.match(transfer, /refresh\(/, 'the transfer rules no longer reach the shared refresh')
  assert.match(pairing, /refresh_history\(/, 'the approval rule no longer reaches the shared refresh')
  assert.match(commands, /_in_state\(/, 'the commands no longer hand Sync policy to the application module')
  const body = refresh.match(/async fn refresh_using\([\s\S]*?\n}\n/)
  assert.ok(body, 'refresh_using is no longer a single function this test can read')
  assert.match(refresh, /pub async fn refresh\([^{]*\{\s*refresh_using\(client, state, verify_server_view\)\.await\s*}/, 'refresh must verify the service view through the engine')
  assert.match(refresh, /pub async fn refresh_history\([^{]*\{\s*refresh_using\(client, state, crate::sync::engine::verify_server_history\)\.await\s*}/, 'the history refresh must verify the service view through the engine')
  assert.match(body[0], /verify\(\s*state,\s*client\.instance_key\(\)/, 'receipts must be checked against the pinned instance key')
  for (const file of ['sync_transfer.rs', 'sync_pairing.rs', 'sync.rs']) {
    const source = read('src-tauri', 'src', 'commands', file)
    assert.doesNotMatch(source, /\.devices\(\)[\s\S]{0,200}state\s*==\s*"approved"[\s\S]{0,80}signing/, `${file} trusts the service listing for an approval`)
  }
  const engine = read('src-tauri', 'sesame-sync', 'src', 'engine.rs')
  for (const rule of ['verify_header_chain', 'verify_header(', 'check_receipt', 'floor_for']) {
    assert.ok(engine.includes(rule), `the engine no longer calls ${rule}`)
  }
  assert.match(engine, /pub fn verify_server_view\([\s\S]*?let update = verify_server_history\(state, instance_key, view\)\?;\s*if update\.newest_is_under_an_older_key\(state\)/, 'the full view check must add the older key rule to the history check')
})

test('an upload is numbered from the local head and its header is planned before it is encrypted', () => {
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const commands = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  assert.match(transfer, /decide_upload\(\s*local\.head_revision\(\),\s*refreshed\.server\.current_revision/, 'the upload decision must compare the local head with the verified service revision')
  assert.match(transfer, /plan_header\([^)]*previous\.as_ref\(\)/, 'the header must name the previous header the device holds')
  const plan = transfer.indexOf('plan.aad()')
  const encrypt = transfer.indexOf('encrypt_bytes(key, &padded, &aad)')
  assert.ok(plan > 0 && encrypt > plan, 'the context that binds a snapshot must be fixed before the vault is encrypted')
  assert.match(transfer, /verify_accepted\(/, 'an accepted upload must be checked against the header that was sent')
  assert.match(commands, /upload_vault_in_state\(/, 'the upload command does not run the application rule')
})

test('one canonical AEAD context, shared by encryption and decryption', () => {
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const commands = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  assert.match(transfer, /header\.aad\(\)/, 'decryption must use the header context')
  assert.match(transfer, /plan\.aad\(\)/, 'encryption must use the planned header context')
  assert.match(commands, /download_vault_in_state\(/, 'the download command does not run the application rule')
  const pairing = read('src-tauri', 'src', 'commands', 'sync_pairing.rs')
  const join = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_join.rs')
  assert.match(join, /head\.aad\(\)/, 'a joining device must decrypt with the header context')
  assert.match(pairing, /join_with_code_in_state\(/, 'the join command does not run the application rule')
  const header = read('src-tauri', 'sesame-sync', 'src', 'header.rs')
  assert.match(header, /pub fn aad\(&self\)/)
})

test('a new device is added only after a code the person typed, and the approver comes from the exchange', () => {
  const pairing = read('src-tauri', 'src', 'commands', 'sync_pairing.rs')
  const applicationPairing = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_pairing.rs')
  const applicationJoin = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_join.rs')
  assert.match(applicationPairing, /pake::answer\(/, 'the approving device must run the exchange')
  assert.match(applicationJoin, /Offer::begin\(/, 'the joining device must run the exchange')
  assert.match(applicationPairing, /verify_confirmation\(/, 'the approver must check the new device proved the code')
  assert.match(applicationJoin, /verify_join\(/, 'the joining device must check the device list and key package through the engine')
  assert.match(pairing, /approve_in_state\(/, 'the approval command does not run the application rule')
  assert.match(pairing, /join_with_code_in_state\(/, 'the join command does not run the application rule')
  const engine = read('src-tauri', 'sesame-sync', 'src', 'engine.rs')
  assert.match(engine, /check\.approver\.signing_key/, 'the joining device must take the approver key from the exchange')
  assert.match(engine, /adding\.signer_device_id != approver\.device_id/, 'the entry that added this device must be signed by the device that gave the code')
  assert.doesNotMatch(pairing, /record_verified|fingerprint/, 'the first-sight trust and fingerprint comparison are gone')
  const pake = read('src-tauri', 'sesame-sync', 'src', 'pake', 'mod.rs')
  assert.match(pake, /CODE_ALPHABET/, 'codes come from a fixed alphabet')
  assert.match(pake, /is_identity\(\)/, 'an identity point must be refused')
})

test('every request that changes state carries a device signature', () => {
  const client = read('src-tauri', 'sesame-app', 'src', 'sync', 'client.rs')
  const methods = [...client.matchAll(/pub async fn (\w+)\([\s\S]*?\n {4}}\n/g)].map((match) => [match[1], match[0]])
  const changing = ['create_vault', 'begin_pairing', 'answer_pairing', 'confirm_pairing', 'cancel_pairing', 'approve', 'remove', 'activate', 'upload', 'reset']
  for (const name of changing) {
    const found = methods.find(([method]) => method === name)
    assert.ok(found, `the client has no ${name}`)
    assert.match(found[1], /self\s*\.write(?:_raw)?\(/, `${name} must send a signed request`)
    assert.match(found[1], /identity/, `${name} must take the device identity that signs`)
  }
  const dispatch = client.match(/async fn write_raw\([\s\S]*?\n {4}}\n/)
  assert.ok(dispatch, 'write_raw is no longer one function this test can read')
  assert.match(dispatch[0], /request_signature_header\(/)
  assert.match(dispatch[0], /&self\.token/, 'the signature must bind the bearer token')
  const wire = read('src-tauri', 'sesame-sync', 'src', 'wire.rs')
  assert.match(wire, /pub fn request_signature_header\(/)
  assert.match(wire, /token,/, 'the shared signature input must bind the bearer token')
  for (const name of ['state', 'device_list', 'devices', 'pairing_status', 'key_package', 'headers', 'snapshot']) {
    const found = methods.find(([method]) => method === name)
    assert.ok(found, `the client has no ${name}`)
    assert.doesNotMatch(found[1], /write_raw|self\s*\.write\(/, `${name} only reads and must not be a signed route`)
  }
})

test('the company-signed Sync floor gates the one place every Sync command connects, and no server input can set it', () => {
  const connection = read('src-tauri', 'src', 'adapters', 'network', 'sync.rs')
  const connect = connection.match(/pub async fn connect\(app: &AppHandle\)[\s\S]*?\n}\n/)
  assert.ok(connect, 'the Sync connect function is no longer something this test can read')
  assert.ok(
    connect[0].indexOf('require_sync_allowed(') !== -1 &&
      connect[0].indexOf('require_sync_allowed(') < connect[0].indexOf('read_service_connection('),
    'connect must check the floor before it reads the connection or any token',
  )
  for (const file of sourceFiles(join('src-tauri', 'src', 'commands'), /\.rs$/)) {
    const source = read(file)
    const body = source.slice(0, source.indexOf('#[cfg(test)]') === -1 ? undefined : source.indexOf('#[cfg(test)]'))
    assert.doesNotMatch(body, /for_target\(|reqwest::Client/, `${file} builds a Sync connection without going through connect`)
  }
  const writers = [
    ...sourceFiles(join('src-tauri', 'src'), /\.rs$/),
    ...sourceFiles(join('src-tauri', 'sesame-app', 'src'), /\.rs$/),
    ...sourceFiles(join('src-tauri', 'sesame-sync', 'src'), /\.rs$/),
  ].filter((file) => {
    const source = read(file)
    const body = source.slice(0, source.indexOf('#[cfg(test)]') === -1 ? undefined : source.indexOf('#[cfg(test)]'))
    return /raise_floor(?:_with)?\(|record_manifest_floor(?:_with)?\(/.test(body)
  })
  assert.deepEqual(
    writers.map((file) => file.replaceAll('\\', '/')).sort(),
    [
      'src-tauri/sesame-app/src/sync/floor.rs',
      'src-tauri/sesame-sync/src/floor.rs',
      'src-tauri/src/adapters/network/sync_floor.rs',
    ],
    'only the company manifest reader may write the Sync floor',
  )
  const floorWrapper = read('src-tauri', 'sesame-app', 'src', 'sync', 'floor.rs')
  assert.match(floorWrapper, /record_manifest_floor_with\(/)
  assert.doesNotMatch(floorWrapper, /write_tagged|raise_floor_with/)
  const floorReader = read('src-tauri', 'src', 'adapters', 'network', 'sync_floor.rs')
  assert.match(floorReader, /configured_endpoint\(\)/)
  assert.match(floorReader, /candidate_trust\(\)/)
  assert.doesNotMatch(floorReader, /capabilit|service_target|read_service/, 'the floor must not read anything a Sync server supplies')
})

test('the service must say it offers Sync in a signed document before this device talks to it', () => {
  const client = read('src-tauri', 'sesame-app', 'src', 'sync', 'client.rs')
  assert.match(client, /fetch_signed_document\(/)
  assert.match(client, /require_sync_enabled\(/)
  const capabilities = read('src-tauri', 'sesame-sync', 'src', 'capabilities.rs')
  assert.match(capabilities, /features\s*\.get\("sync"\)/)
})

test('removing a device rotates the vault key and leaving does the same', () => {
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const commands = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  const sync = read('src-tauri', 'src', 'commands', 'sync.rs')
  const rekey = transfer.match(/async fn rekey_without_in_state\([\s\S]*?\n}\n/)
  assert.ok(rekey, 'rekey_without_in_state is no longer one function this test can read')
  assert.match(rekey[0], /fill_secret\(&mut \*new_key\)/)
  assert.match(rekey[0], /prepared\.take_all_shown\(shown_kit, /, 'a vault key change must use the key and kit the person was shown')
  assert.match(rekey[0], /remove_entry\(/)
  assert.match(rekey[0], /rotate_entry\(/)
  assert.match(rekey[0], /client\.remove\(/, 'a removal must post to the removal route')
  assert.match(rekey[0], /client\.rotate\(/, 'a rotation must post to the rotation route, since the service refuses it on the removal route')
  assert.match(rekey[0], /every_member_has_the_newer_key\(/, 'a vault key change must wait until every device has the newer key')
  assert.match(rekey[0], /survivor_packages\(/)
  assert.match(rekey[0], /master_password_proof\(state, master_password, LOCKED\)/)
  assert.match(rekey[0], /confirm_master_password\(unlocked, &proof\)/, 'removing a device no longer checks the master password')
  assert.match(transfer, /seal_for_recipient\(new_key, &recipient, vault_id, epoch\)/)
  const leave = transfer.match(/async fn leave_vault_in_state\([\s\S]*?\n}\n/)
  assert.ok(leave, 'leave_vault_in_state is no longer one function this test can read')
  assert.match(leave[0], /rekey_without_in_state\(/, 'leaving must rekey for the devices that stay')
  assert.match(leave[0], /subject: Some\(own_device_id\)/, 'leaving must remove this device from the rekey')
  assert.match(leave[0], /adopt_locally: false/, 'a leaving device must not adopt the new vault key')
  assert.match(commands, /leave_vault_in_state\(/, 'the leave command does not run the application rule')
  assert.match(commands, /rekey_without_in_state\(/, 'the remove and rotate commands do not run the application rule')
  assert.match(sync, /leave_vault\(/, 'turning Sync off no longer leaves the vault')
})

test('the lifecycle is reachable from the interface', () => {
  const controller = read('src', 'lib', 'controllers', 'sync-controller.ts')
  for (const command of [
    'sync_create_vault',
    'sync_pairing_code',
    'sync_approve_with_code',
    'sync_cancel_pairing',
    'sync_join_with_code',
    'sync_take_new_key',
    'sync_list_conflict_backups',
    'sync_restore_conflict_backup',
    'sync_remove_device',
    'sync_disable',
    'sync_now',
    'sync_coordinator_status',
    'sync_status',
  ]) {
    assert.ok(controller.includes(`'${command}'`), `the interface cannot reach ${command}`)
  }
  assert.match(controller, /'sync_remove_device',\s*\{[\s\S]*?masterPassword/, 'removing a device must ask for the master password')
})

test('a fork or a disagreement stops Sync and is shown, never applied', () => {
  const application = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  const join = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_join.rs')
  const arms = [...application.matchAll(/^ {8}(Ok|Err)\(([^\n]*)\) => \{\n([\s\S]*?)^ {8}\}/gm)]
    .filter((arm) => arm[3].includes('view.alarm = Some('))
    .map((arm) => `${arm[1]}(${arm[2]})`)
  assert.deepEqual(arms, ['Err(SyncError::NotFound)', 'Err(SyncFailure::Fork(message))'], 'the status view raises the alarm for something other than a reset vault or a proven disagreement')
  assert.equal([...application.matchAll(/view\.alarm = Some\(/g)].length, 2, 'the status view sets the alarm somewhere new')
  assert.match(application, /Err\(SyncFailure::Fork\(message\)\) => \{\n[^}]*view\.alarm = Some\(message\);/, 'the alarm for a disagreement must sit inside the Fork arm')
  assert.match(application, /fn present_proof\(/)
  assert.match(join, /present_proof/)
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const failure = read('src-tauri', 'sesame-app', 'src', 'sync', 'failure.rs')
  assert.match(failure, /Self::Fork\(_\) => Outcome::Halt\(Halt::Fork\)/, 'a fork no longer stops the coordinator')
  assert.match(failure, /ProofKind::DeviceList \| ProofKind::History => Self::Fork\(/, 'a broken device list or history is no longer a fork')
  const classifier = transfer.match(/pub fn classify_transfer_failure\([\s\S]*?\n}\n/)
  assert.ok(classifier, 'classify_transfer_failure is no longer one function this test can read')
  assert.match(classifier[0], /failure\.outcome\(\)/, 'a failed transfer is no longer classified by its kind')
  for (const [name, pattern] of [
    ['outcome', /pub fn outcome\(&self\) -> Outcome \{[\s\S]*?\n {4}\}\n/],
    ['service_outcome', /fn service_outcome\([\s\S]*?\n\}\n/],
  ]) {
    const body = failure.match(pattern)
    assert.ok(body, `${name} is no longer one function this test can read`)
    assert.doesNotMatch(body[0], /contains\(|starts_with\(|strip_prefix\(|==\s*"|message\s*==/, `${name} decides by searching message text`)
  }
  assert.doesNotMatch(failure, /impl From<(String|&str)> for SyncFailure/, 'any text error can turn into a retry through ?, so a fork could be downgraded without a compile error')
  const background = [
    [transfer, 'pub async fn upload_on_in_state('],
    [transfer, 'pub async fn reconcile_pending_upload_in_state('],
    [transfer, 'pub async fn upload_vault_in_state('],
    [transfer, 'pub fn decrypt_remote('],
    [transfer, 'async fn fetch_remote('],
    [transfer, 'pub async fn download_vault_in_state('],
    [transfer, 'pub async fn run_one_transfer_in_state'],
    [application, 'async fn history_for_peers('],
    [application, 'pub async fn refresh('],
  ]
  for (const [source, start] of background) {
    const at = source.indexOf(start)
    assert.ok(at >= 0, `${start} is missing`)
    const body = source.slice(at, source.indexOf('\n}\n', at))
    assert.doesNotMatch(body, /present_proof|map_err\(present\)|"sync_fork:/, `${start} turns a proof failure into text, which the background run would retry instead of stopping`)
  }
  const commands = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  assert.match(commands, /finish_run_in_state\(/, 'sync_now no longer hands a finished run to the application module')
  const finish = transfer.match(/pub fn finish_run_in_state\([\s\S]*?\n}\n/)
  assert.ok(finish, 'finish_run_in_state is no longer one function this test can read')
  assert.match(finish[0], /classify_transfer_failure\(&failure\)/, 'sync_now no longer classifies a failed transfer in the application module')
  const panel = read('src', 'lib', 'ui', 'SyncPanel.svelte')
  assert.match(panel, /describeCoordinatorState\(\$syncPanel\.coordinator\)/)
  const host = read('src', 'lib', 'controllers', 'sync-controller.ts')
  assert.match(host, /Your devices disagree/)
})

test('only applying, checkpointing and choosing an upload base wait for a version under the held key', () => {
  const application = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const pairing = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_pairing.rs')
  for (const [source, name] of [[transfer, 'take_new_key_checked'], [transfer, 'rekey_without_in_state'], [application, 'upgrade_device_key_in_state'], [pairing, 'approve_in_state'], [application, 'sync_status_in_state']]) {
    const text = fn(source, name)
    assert.match(text, /refresh_history\(client, &local\)/, `${name} must work while Sync waits for a version under the new key`)
    assert.doesNotMatch(text, /[^_]refresh\(client/, `${name} must not stop while Sync waits for a version under the new key`)
  }
  assert.match(fn(application, 'sync_status_in_state'), /newest_is_under_an_older_key\(&local\)[\s\S]{0,120}OLDER_KEY_HEAD/, 'the status view must still say Sync waits for the new key')
  assert.match(fn(transfer, 'fetch_remote'), /refresh\(client, local\)/, 'a download must not apply a version under an older key')
  const run = fn(transfer, 'run_one_transfer_in_state')
  assert.match(run, /refresh\(client, &local\)\.await\?;\s*require_activated\(&refreshed, &local\)\?;\s*record_checkpoint_if_due_in_state/, 'an idle run must hold the key and wait for a version under it before it signs a checkpoint')
  const publish = fn(transfer, 'must_publish_after_key_change')
  assert.match(publish, /head\.vault_epoch < local\.activated_epoch/, 'publishing again after a key change must follow the stored epoch')
  assert.doesNotMatch(publish, /server\.vault_epoch/, 'publishing again after a key change must not follow the unsigned state answer')
  const upload = fn(transfer, 'upload_checked')
  assert.ok(upload.indexOf('new_kit_on_screen()') !== -1 && upload.indexOf('new_kit_on_screen()') < upload.indexOf('upload_on_in_state('), 'nothing may upload under the new key while its recovery kit is on screen')
    assert.match(fn(transfer, 'upload_or_take_the_winner'), /!has_local_changes\s*&& matches!\(lost\.outcome\(\), Outcome::Halt\(Halt::Conflict/, 'only a run with no local edits may take the winner of a lost race')
  assert.match(application, /if self\.load_state\(\)\?\.as_ref\(\) != Some\(read\) \{\s*return Ok\(\(\)\);/, 'a save must not bring back a Sync state that was turned off')
  assert.equal((fn(transfer, 'upload_on_in_state').match(/save_state_while_on\(/g) ?? []).length, 2, 'an upload must not bring back a Sync state that was turned off')
  assert.doesNotMatch(fn(transfer, 'upload_on_in_state'), /store\.save_state\(/, 'an upload must not bring back a Sync state that was turned off')
  assert.match(fn(transfer, 'download_checked'), /save_state_while_on\(&next\)/, 'a download must not bring back a Sync state that was turned off')
  assert.doesNotMatch(fn(transfer, 'download_checked'), /store\.save_state\(/, 'a download must not bring back a Sync state that was turned off')
  assert.match(fn(transfer, 'take_new_key_in_state'), /let generation = state\s*\.begin_new_kit\(\)\s*\.ok_or_else\(\|\| TAKE_UNDER_WAY\.to_string\(\)\)\?;\s*let taken = take_new_key_checked/, 'the kit wait must start before the new key is saved')
  assert.match(fn(transfer, 'take_new_key_in_state'), /Err\(error\) => \{\s*state\.withdraw_new_kit\(generation\);/, 'a failed take must end only its own wait')
  assert.match(read('src-tauri', 'src', 'adapters', 'platform', 'desktop_shell.rs'), /fn ensure_main_window[\s\S]*?\.on_page_load\(\|window, payload\| \{\s*if payload\.event\(\) == PageLoadEvent::Started \{[\s\S]*?state\.forget_new_kits\(\);/, 'a loaded or reloaded main window has lost the kit, so the wait must end with it')
  const sealing = fn(transfer, 'upload_on_in_state')
  const locked = sealing.indexOf('.session\n            .lock()')
  assert.ok(locked !== -1 && sealing.indexOf('new_kit_on_screen()', locked) !== -1 && sealing.indexOf('new_kit_on_screen()', locked) < sealing.indexOf('open_payload()', locked), 'the kit wait must be checked again under the session lock before the vault is encrypted')
  const commands = read('src-tauri', 'src', 'commands', 'sync_transfer.rs')
  assert.match(commands, /pub fn sync_confirm_new_kit\(state: tauri::State<'_, VaultState>, generation: u64\) \{\s*state\.confirm_new_kit\(generation\);\s*}/)
  assert.match(read('src-tauri', 'permissions', 'desktop.toml'), /"sync_confirm_new_kit"/)
  assert.match(read('src', 'lib', 'controllers', 'sync-controller.ts'), /invoke\('sync_confirm_new_kit', \{ generation \}\)/)
})

test('a fork found by a management action or the conflict details is stored before the error returns', () => {
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const application = read('src-tauri', 'sesame-app', 'src', 'application', 'sync.rs')
  const pairing = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_pairing.rs')
  for (const [source, name, call] of [
    [pairing, 'approve_in_state', 'refresh_history'],
    [transfer, 'take_new_key_checked', 'refresh_history'],
    [transfer, 'rekey_without_in_state', 'refresh_history'],
    [transfer, 'sync_conflict_details_in_state', 'fetch_remote'],
    [application, 'upgrade_device_key_in_state', 'refresh_history'],
  ]) {
    assert.match(fn(source, name), new RegExp(`${call}\\(client, &local\\)\\s*\\.await\\s*\\.inspect_err\\(\\|failure\\| store\\.note_fork\\(failure\\)\\)\\?;`), `${name} returns a fork without storing it`)
  }
  const approve = fn(pairing, 'approve_in_state')
  const prompt = approve.indexOf('confirm(NativePrompt::for_device_pairing')
  const recheck = approve.indexOf('store.require_no_fork_alarm()', prompt)
  assert.ok(prompt !== -1 && recheck !== -1 && recheck < approve.indexOf('deliver_key_package('), 'an approval must check the fork alarm again after the dialog and before it delivers the key')
  assert.match(fn(application, 'history_for_peers'), /let plain = headers_through_head\([\s\S]*?verify_header_chain\(&update\.list, None, &plain\)/, 'peer history must stop at the verified head before it is checked')
  assert.match(fn(application, 'headers_through_head'), /\.filter\(\|header\| header\.revision <= head_revision\)/)
})

test('Sync does not post a checkpoint while a vault key change is unfinished', () => {
  const transfer = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const checkpoint = transfer.match(/pub async fn record_checkpoint_if_due_in_state\([\s\S]*?\n}\n/)
  assert.ok(checkpoint, 'record_checkpoint_if_due_in_state is no longer one function this test can read')
  assert.match(checkpoint[0], /require_no_pending_key_change\(\)/)
  assert.match(transfer, /record_checkpoint_if_due_in_state\(state, store, client, &local, &refreshed\)/, 'the transfer rule no longer records a due checkpoint')
})

test('an upload or download connects again so the version floor and server pin are checked right before it', () => {
  const source = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const start = source.indexOf('pub async fn run_one_transfer_in_state')
  assert.ok(start >= 0, 'run_one_transfer_in_state is missing')
  const body = source.slice(start, source.indexOf('\n}\n', start))
  const transfers = [...body.matchAll(/(download_vault_in_state|upload_or_take_the_winner)\(state, store, (&?\w+)/g)]
  assert.equal(transfers.length, 3)
  assert.equal([...body.matchAll(/let transfer =/g)].length, 2, 'the run binds the transfer connection somewhere other than its two branches')
  const split = body.indexOf('if server.current_revision > local.head_revision()')
  const branches = [body.slice(body.indexOf('if has_local_changes ||'), split), body.slice(split)]
  for (const branch of branches) {
    const bound = branch.indexOf('let transfer = reconnect().await?;')
    assert.ok(bound >= 0, 'a transfer branch does not reconnect')
    for (const [call, kind, client] of branch.matchAll(/(download_vault_in_state|upload_or_take_the_winner)\(state, store, (&?\w+)/g)) {
      assert.equal(client, '&transfer', `the ${kind} reuses an earlier connection`)
      assert.ok(bound < branch.indexOf(call), `the ${kind} does not reconnect first in its own branch`)
    }
  }
  assert.doesNotMatch(body, /upload_vault_in_state\(/, 'the run uploads without the lost race rule')
  const winner = source.slice(source.indexOf('async fn upload_or_take_the_winner('), source.indexOf('\n}\n', source.indexOf('async fn upload_or_take_the_winner(')))
  assert.match(winner, /upload_vault_in_state\(state, store, transfer\)/)
  assert.match(winner, /download_vault_in_state\(state, store, transfer, effects\)/)
  assert.match(read('src-tauri', 'src', 'commands', 'sync_transfer.rs'), /\|\| connect\(app\),/)
})

test('the fake device protection used by tests never reaches a normal build', () => {
  const manifest = readFileSync(join(root, 'src-tauri', 'Cargo.toml'), 'utf8')
  assert.match(manifest, /^\[workspace\]\nresolver = "2"\n/m)
  const sections = manifest.split(/^(?=\[)/m)
  const withFeature = sections.filter((section) => section.includes('test-support'))
  assert.deepEqual(withFeature.map((section) => section.split('\n')[0]), ['[dev-dependencies]'])
  assert.match(manifest, /^\[dependencies\][\s\S]*?^sesame-app = \{ path = "sesame-app" \}$/m)
  const protection = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'sync', 'protection.rs'), 'utf8')
  assert.doesNotMatch(protection, /#\[cfg\(not\(test\)\)\]/, 'protection.rs')
  assert.match(protection, /#\[cfg\(not\(any\(test, feature = "test-support"\)\)\)\]/, 'protection.rs')
  const shared = readFileSync(join(root, 'src-tauri', 'sesame-sync', 'src', 'lib.rs'), 'utf8')
  assert.match(shared, /#\[cfg\(test\)\]\nmod test_support;/, 'the fake protector must stay a test-only module')
  assert.doesNotMatch(shared, /test-support/, 'the shared crate must not grow a fake protection feature')
})

test('a resolution with nothing to resolve reaches the window as one shared code', () => {
  const backend = read('src-tauri', 'sesame-app', 'src', 'application', 'sync_transfer.rs')
  const controller = read('src', 'lib', 'controllers', 'sync-controller.ts')
  const code = backend.match(/pub const NO_CONFLICT: &str =\s*"([a-z_]+:)/)
  assert.ok(code, 'NO_CONFLICT no longer starts with a code')
  assert.match(controller, new RegExp(`const NO_CONFLICT_PREFIX = '${code[1]}'`))
})
