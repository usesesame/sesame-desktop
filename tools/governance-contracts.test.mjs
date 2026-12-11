import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'
import { lexRust, rustScan, withoutTestItems } from './rust-source-scan.mjs'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')

const { fieldReads, functionsCalling, hiddenCode, importsAs, receiversOf, referencesWithoutCall, renamedImports, guardProfile, reaching, testFilesWithoutDeclaration } = rustScan(join(root, 'src-tauri'))
const policyBullet = (start) => {
  const raw = read('.github', 'SECURITY.md')
  const at = raw.indexOf(`\n- ${start}`)
  assert.ok(at >= 0, `the security policy has no bullet that starts: ${start}`)
  const rest = raw.slice(at + 3)
  const end = rest.search(/\n- /)
  return (end < 0 ? rest : rest.slice(0, end)).replace(/\s+/g, ' ')
}
const alwaysNeedles = ['require_release_presence(', 'presence.require(', '.require_password_since(']
const readNeedles = ['require_secret_read_presence(', 'require_secret_read_presence_in_session(', 'check_secret_read_presence(', 'require_everyday_release(', 'require_everyday_release_at(', 'check_everyday_release(', 'check_everyday_release_at(']
const gateNeedles = [...alwaysNeedles, ...readNeedles]
const passwordNeedles = ['master_password_proof(', 'require_master_password_in_state(', 'verify_master_password_now_in_state(', 'prove_master_password(', 'prove_rotation_credentials(', 'prove_pin_revocation(', 'verify_password_and_commit_in(', 'SecretProof::master_password(', 'SecretProof::recovery_kit(', 'unwrap_key_with_password(', 'verify_master_password(', 'grant_with_password_in(', 'grant_with_proof(']
const strictNeedles = ['self.require(']

const workflows = readdirSync(join(root, '.github', 'workflows'))
  .filter((name) => /\.(ya?ml)$/.test(name))
  .map((name) => join('.github', 'workflows', name))
  .sort()

const topLevelPermissions = (body) => {
  const start = body.match(/^permissions:\s*$/m)
  assert.ok(start, 'the workflow declares no top-level permissions block')
  const rest = body.slice(start.index + start[0].length)
  const end = rest.search(/^[^\s#]/m)
  return end >= 0 ? rest.slice(0, end) : rest
}

const jobBlock = (body, job) => {
  const start = body.indexOf(`\n  ${job}:\n`)
  assert.ok(start >= 0, `the ${job} job is missing from the workflow`)
  const rest = body.slice(start + 1)
  const afterFirst = rest.indexOf('\n') + 1
  const next = rest.slice(afterFirst).match(/^ {2}[a-z0-9_-]+:$/m)
  return next ? rest.slice(0, afterFirst + next.index) : rest
}

const runScriptBlocks = (body) => {
  const lines = body.split('\n')
  const scripts = []
  for (let index = 0; index < lines.length; index += 1) {
    const match = lines[index].match(/^(\s*)run:\s*(.*)$/)
    if (!match) continue
    const [, indentation, value] = match
    if (!/^[>|][+-]?\s*$/.test(value)) {
      scripts.push(value)
      continue
    }
    const content = []
    while (index + 1 < lines.length) {
      const line = lines[index + 1]
      if (line.trim() !== '' && line.match(/^\s*/)[0].length <= indentation.length) break
      content.push(line)
      index += 1
    }
    scripts.push(content.join('\n'))
  }
  return scripts
}

test('every workflow declares permissions and pins every third-party action', () => {
  assert.ok(workflows.length >= 4, `expected this repository's workflows, found ${workflows.length}`)

  const missingPermissions = []
  const unpinned = []
  for (const workflow of workflows) {
    const body = read(workflow)
    if (!/^permissions:\s*$/m.test(body)) missingPermissions.push(workflow)
    for (const [, action] of body.matchAll(/uses:\s*([^\s#]+)/g)) {
      if (action.startsWith('./')) continue
      if (!/@[0-9a-f]{40}$/.test(action)) unpinned.push(`${workflow}: ${action}`)
    }
  }
  assert.deepEqual(missingPermissions, [], `these workflows inherit their permissions:\n  ${missingPermissions.join('\n  ')}`)
  assert.deepEqual(unpinned, [], `a moved tag would change what these runs execute:\n  ${unpinned.join('\n  ')}`)
})

test('a workflow that writes says so at the job that writes', () => {
  for (const workflow of workflows) {
    const body = read(workflow)
    const entries = [...topLevelPermissions(body).matchAll(/^\s+([a-z-]+):\s*([a-z-]+)\s*$/gm)]
      .map(([, key, value]) => `${key}: ${value}`)
    assert.deepEqual(
      entries,
      ['contents: read'],
      `${workflow} should default to exactly contents: read at the top and widen per job`,
    )
  }
  for (const [workflow, signingJob, publishJob] of [
    ['release-early-access.yml', 'sign-and-attest', 'publish-candidate'],
    ['release-linux-early-access.yml', 'sign-and-attest', 'publish'],
  ]) {
    const body = read('.github', 'workflows', workflow)
    const job = jobBlock(body, signingJob)
    assert.match(job, /^\s+id-token:\s*write\s*$/m, `${workflow} signs keylessly in ${signingJob} and needs an OIDC token there`)
    assert.match(job, /^\s+environment:\s*release-build\s*$/m, `${workflow} should build ${signingJob} behind its protected environment`)
    const publishBlock = jobBlock(body, publishJob)
    assert.match(
      publishBlock,
      /^\s+environment:\s*release-publish\s*$/m,
      `${workflow} should publish behind its protected environment`,
    )
  }
})

test('the Windows release build resolves the public keys without a signing key or OIDC identity', () => {
  const body = read('.github', 'workflows', 'release-early-access.yml')
  const build = jobBlock(body, 'build')
  assert.doesNotMatch(build, /^\s+environment:/m, 'the release build compiles the app and must run outside every key environment')
  for (const key of ['SESAME_CAPABILITY_PUBLIC_KEY', 'SESAME_UPDATER_PUBLIC_KEY', 'SESAME_RELEASE_CANDIDATE_PUBLIC_KEY']) {
    assert.match(build, new RegExp(`\\$\\{\\{ vars\\.${key} \\}\\}`), `the release build reads ${key} from a repository variable`)
  }
  assert.doesNotMatch(build, /id-token/, 'the release build must not be able to mint an OIDC token')
  for (const secret of ['TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD', 'SESAME_RELEASE_CANDIDATE_SIGNING_KEY']) {
    assert.doesNotMatch(build, new RegExp(secret), `${secret} must not be available to the release build`)
  }
  const sign = jobBlock(body, 'sign-and-attest')
  assert.match(sign, /^\s+id-token:\s*write\s*$/m, 'the signing job needs an OIDC token for keyless Sigstore')
  assert.match(sign, /^\s+environment:\s*release-build\s*$/m, 'the signing job must run behind its protected environment')
})

test('the Linux release build resolves the capability key without a signing key or OIDC identity', () => {
  const body = read('.github', 'workflows', 'release-linux-early-access.yml')
  const build = jobBlock(body, 'build-and-test')
  assert.doesNotMatch(build, /^\s+environment:\s*release-build\s*$/m, 'the Linux release build must not run behind the signing environment')
  assert.doesNotMatch(build, /id-token/, 'the Linux release build must not be able to mint an OIDC token')
  assert.doesNotMatch(build, /SESAME_RELEASE_CANDIDATE_SIGNING_KEY/, 'the candidate signing key must not be available to the Linux release build')
  const sign = jobBlock(body, 'sign-and-attest')
  assert.match(sign, /^\s+id-token:\s*write\s*$/m, 'the Linux signing job needs an OIDC token for keyless Sigstore')
  assert.match(sign, /^\s+environment:\s*release-build\s*$/m, 'the Linux signing job must run behind its protected environment')
})

test('release build outputs reach the signing jobs as data, never as script text', () => {
  const body = read('.github', 'workflows', 'release-early-access.yml')
  for (const script of runScriptBlocks(body)) {
    assert.doesNotMatch(script, /needs\.build\.outputs/, 'a build job output is pasted into a run script')
    assert.doesNotMatch(script, /steps\.installer\.outputs\.path/, 'the installer path is pasted into a run script')
  }
  const sign = jobBlock(body, 'sign-and-attest')
  assert.match(sign, /^\s+EXPECTED_INSTALLER:\s*\$\{\{\s*needs\.build\.outputs\.installer\s*\}\}\s*$/m, 'the expected installer name must arrive as environment data')
  assert.match(sign, /^\s+EXPECTED_SHA256:\s*\$\{\{\s*needs\.build\.outputs\.installer-sha256\s*\}\}\s*$/m, 'the expected installer digest must arrive as environment data')
  assert.match(sign, /^\s+INSTALLER_PATH:\s*\$\{\{\s*steps\.installer\.outputs\.path\s*\}\}\s*$/m, 'the signing step must read its path from the environment')
  assert.doesNotMatch(sign, /build-output/, 'the signing job must not reach into the build job output directory')
  assert.doesNotMatch(sign, /verify-updater-artifact/, 'the signing job must not run a verifier compiled by the build job')
  assert.doesNotMatch(sign, /SESAME_RELEASE_CANDIDATE_SIGNING_KEY/, 'the candidate signing key must stay out of the updater signing job')
  const receipt = jobBlock(body, 'candidate-receipt')
  assert.match(receipt, /^\s+needs:\s*\[sign-and-attest, verify-fresh\]\s*$/m, 'the candidate receipt must run after independent verification and must be able to read the manifest from the signing job')
  assert.match(receipt, /^\s+environment:\s*release-build\s*$/m, 'the candidate receipt runs behind the protected release environment')
  assert.match(receipt, /^\s+permissions:\s*\n\s+contents:\s*read\s*$/m, 'the candidate receipt only reads repository contents')
  assert.doesNotMatch(receipt, /id-token/, 'the candidate receipt must not mint an OIDC token')
  assert.match(receipt, /SESAME_RELEASE_CANDIDATE_SIGNING_KEY/, 'the candidate receipt holds the candidate signing key')
  assert.doesNotMatch(receipt, /cargo|desktop:host:stage|rust-toolchain/, 'the candidate receipt must not compile or stage build tools')
  assert.match(receipt, /needs\.verify-fresh\.outputs\.candidate-sha256/, 'the receipt must compare the prepared candidate against the independent job digest')
  assert.match(receipt, /create-updater-artifacts\.mjs --sign/, 'the receipt must sign prepared data only')
  assert.doesNotMatch(receipt, /SESAME_UPDATER_VERIFY_BIN|verify-updater-artifact/, 'the receipt must not execute a compiled verifier')
  const verify = jobBlock(body, 'verify-fresh')
  assert.match(verify, /name: sesame-candidate-input-/, 'independent verification must publish prepared candidate data')
  assert.doesNotMatch(verify, /SESAME_RELEASE_CANDIDATE_SIGNING_KEY|TAURI_SIGNING_PRIVATE_KEY/, 'the verifier build must not have private signing keys')
  assert.match(receipt, /name:\s*sesame-candidate-\$\{\{ github\.ref_name \}\}\n\s+path:\s*candidate-receipt\s*$/m, 'the candidate receipt uploads the candidate files from their own directory')
  const publish = jobBlock(body, 'publish-candidate')
  assert.match(publish, /needs:[^\n]*candidate-receipt/, 'publish waits for the candidate receipt')
  assert.match(publish, /name:\s*sesame-candidate-\$\{\{ github\.ref_name \}\}\n\s+path:\s*release-handoff\s*$/m, 'publish merges the candidate files into the handoff directory')
})

test('the Windows release signs a Sync floor from the committed minimum version', () => {
  const minimum = readFileSync(join(root, 'release', 'sync-minimum-version.txt'), 'utf8')
  assert.match(minimum, /^\d+\.\d+\.\d+\r?\n$/, 'the minimum Sync version must be one major.minor.patch line')
  const body = readFileSync(join(root, '.github', 'workflows', 'release-early-access.yml'), 'utf8')
  const receipt = jobBlock(body, 'candidate-receipt')
  assert.match(receipt, /SESAME_SYNC_MINIMUM_VERSION = \(Get-Content -Raw -LiteralPath release\/sync-minimum-version\.txt\)\.Trim\(\)\s+node tools\/create-updater-artifacts\.mjs --sign/, 'the floor is signed with the committed minimum version')
  assert.match(receipt, /Test-Path -LiteralPath \$env:SESAME_SYNC_FLOOR_FILE\)\) \{ throw[^\n]*\n\s+node tools\/create-static-update-manifest\.mjs/, 'a release without a signed floor must fail before the manifest is written')
  assert.doesNotMatch(body.replace(receipt, ''), /SESAME_SYNC_MINIMUM_VERSION|SESAME_SYNC_FLOOR_FILE/, 'only the receipt job may handle the floor')
})

test('the Linux workflow passes plain manifest filenames to the handoff tools', () => {
  const body = read('.github', 'workflows', 'release-linux-early-access.yml')
  const calls = body.split('\n').filter((line) => /tools\/(verify-linux-handoff|verify-linux-release-evidence|create-linux-release-candidate|create-linux-sigstore-evidence)\.mjs\s+release-handoff/.test(line))
  assert.ok(calls.length >= 1, 'the workflow must call a handoff tool on one line')
  for (const line of calls) assert.match(line, /"\$\(basename /, `a handoff tool needs a bare filename: ${line.trim()}`)
})

test('a release a maintainer already published does not fail the stays-unpublished check', () => {
  const cases = [
    ['release-linux-early-access.yml', '\n  publish:\n', 'Prove the release stays unpublished'],
    ['release-early-access.yml', '\n  publish-candidate:\n', 'Prove the release stays unpublished'],
  ]
  for (const [file, jobStart, stepName] of cases) {
    const body = read('.github', 'workflows', file)
    const job = body.slice(body.indexOf(jobStart))
    assert.match(job, /name: Record when this job started\n\s+run: echo "JOB_STARTED_AT=\$\(date -u [^\n]*>> "\$GITHUB_ENV"/, `${file} must record the job start before it publishes`)
    const step = job.slice(job.indexOf(`name: ${stepName}`))
    const block = step.slice(0, step.indexOf('\n      - name:', 10))
    assert.match(block, /--json isDraft,publishedAt/, `${file} must read when the release was published`)
    assert.match(block, /"\$published_at" < "\$JOB_STARTED_AT"\s*\]\]; then[\s\S]*?exit 0/, `${file} must pass when the release was published before this job started`)
    assert.match(block, /This job published the release[^\n]*>&2\n\s+exit 1/, `${file} must still fail when this job published the release`)
  }
})

test('every job a workflow depends on exists in that workflow', () => {
  for (const workflow of workflows) {
    const body = read(workflow)
    const names = new Set([...body.matchAll(/^ {2}([a-z0-9_-]+):$/gm)].map(([, name]) => name))
    for (const [, list] of body.matchAll(/^\s+needs:\s*(.+)$/gm)) {
      for (const name of list.replaceAll('[', ' ').replaceAll(']', ' ').split(',')) {
        const job = name.trim()
        if (!job) continue
        assert.ok(names.has(job), `${workflow} requires job ${job}, which the workflow does not define`)
      }
    }
  }
})

test('review routing names paths that exist in this repository', () => {
  const owners = read('.github', 'CODEOWNERS')
  assert.match(owners, /^\*\s+@/m, 'the repository has no default owner')
  for (const control of ['/.github/', '/package.json']) {
    assert.ok(owners.includes(control), `the repository does not route ${control}`)
  }
  for (const control of ['/package-lock.json', '/src-tauri/Cargo.lock']) {
    assert.ok(owners.includes(control), `the repository does not route ${control}`)
  }
  for (const [, routed] of owners.matchAll(/^(\/[^\s#]+)/gm)) {
    assert.ok(
      existsSync(join(root, routed.slice(1))),
      `CODEOWNERS routes ${routed}, which does not exist in this repository`,
    )
  }
})

test('every dependency ecosystem this repository uses is updated', () => {
  const body = read('.github', 'dependabot.yml')
  for (const ecosystem of ['npm', 'cargo', 'github-actions']) {
    assert.match(body, new RegExp(`package-ecosystem: ${ecosystem}\\b`), `dependabot does not update ${ecosystem}`)
  }
})

test('the security policy tells a reporter where to send a vulnerability', () => {
  const path = join('.github', 'SECURITY.md')
  assert.ok(statSync(join(root, path)).isFile())
  const body = read(path)
  assert.match(body, /Do not open a public issue/i, 'the policy does not say to report privately')
  assert.match(body, /Report a vulnerability/, 'the policy does not name the private reporting route')
  assert.match(body, /## Scope/, 'the policy has no scope, so a reporter cannot tell what counts')
  assert.match(body, /vault/i, 'the policy is not scoped to this product')
})


test('the security policy records the limits of the command line tool', () => {
  const body = read('.github', 'SECURITY.md').replace(/\s+/g, ' ')
  assert.match(body, /On Linux the `sesame` command only checks that the program answering on its socket runs as you/)
  assert.match(body, /can print values it made up, but it never gets a real value from your vault/)
  assert.match(body, /Windows offers no terminal allowance/)
  assert.match(body, /Sesame turns terminal requests away for 15 seconds/)
  assert.match(body, /except the first one since your last Allow/)
  assert.match(body, /`sesame --help` lists the same codes/)
  assert.match(body, /while the vault is locked, the window asks for the master password again after you unlock/)
  assert.match(body, /The allowance also ends when the vault locks and when almost anything in the vault changes/)
  assert.match(body, /may be asked again before five minutes pass/)
  assert.doesNotMatch(body, /does not end it/)
  const tests = read('src-tauri', 'sesame-app', 'src', 'application', 'cli_tests.rs')
  assert.match(tests, /fn a_save_in_the_window_ends_an_allowance\(\)/)
  assert.match(tests, /fn a_favourite_change_in_the_window_ends_an_allowance\(\)/)
  assert.match(body, /Anything the `sesame` command prints in a terminal can be read by other programs running as you/)
})

test('the security policy states the secret read limits that release.rs enforces', () => {
  const release = read('src-tauri', 'sesame-app', 'src', 'release.rs')
  const seconds = (name) => {
    const match = release.match(new RegExp(`pub const ${name}: Duration = Duration::from_secs\\(([0-9* ]+)\\);`))
    assert.ok(match, `${name} is not a plain number of seconds in release.rs`)
    return match[1].split('*').reduce((product, factor) => product * Number(factor.trim()), 1)
  }
  const count = (name) => {
    const match = release.match(new RegExp(`pub const ${name}: usize = (\\d+);`))
    assert.ok(match, `${name} is not a plain count in release.rs`)
    return Number(match[1])
  }
  const words = { 1: 'one', 2: 'two' }
  assert.equal(seconds('SECRET_BURST_SHORT_WINDOW'), 60)
  const longMinutes = seconds('SECRET_BURST_LONG_WINDOW') / 60
  const reads = policyBullet('By default, after you unlock')
  assert.ok(reads.includes('Sesame shows, copies and auto-types a saved secret without asking again'))
  assert.ok(reads.includes(`after ${count('SECRET_BURST_SHORT_LIMIT')} in one minute or ${count('SECRET_BURST_LONG_LIMIT')} in ${longMinutes} minutes it asks for your master password before the next one`))
  assert.ok(reads.includes('Entering it starts the count again, and so does the next unlock'))
  assert.ok(reads.includes('Checking the whole vault for breached passwords counts as one read'))
  assert.ok(reads.includes('Saving a password, a 2FA secret or another covered secret counts as one read too'))
  assert.ok(reads.includes('The count limits how fast secrets can be read, not how many'))
  assert.ok(reads.includes('is never asked before the vault locks'))
  assert.ok(reads.includes('They can also approve browser fills, which neither the count nor the setting covers'))
  assert.match(release, /fn master_password_confirmation_or_new_lock_generation_resets_a_tripped_burst\(\)/, 'a master password check or a new unlock no longer resets the count')
  assert.match(release, /fn the_window_prompt_and_a_proof_reset_a_tripped_burst_too\(\)/, 'the window prompt or a proof no longer resets the count')
  const grantMinutes = words[seconds('PRESENCE_TTL') / 60]
  assert.ok(grantMinutes, 'PRESENCE_TTL is no longer a whole number of minutes the policy can name')
  const grant = policyBullet('A master password check covers the next')
  assert.ok(grant.includes(`A master password check covers the next ${grantMinutes} minutes, and almost any change to the vault ends it early`))
  assert.ok(grant.includes(`someone who takes over the window in those ${grantMinutes} minutes gets what the check protects`))
  assert.ok(grant.includes('Unlocking with a PIN, Windows Hello or the recovery kit does not count'))
  assert.doesNotMatch(read('.github', 'SECURITY.md'), /Showing or copying a saved secret asks for your master password/)

  assert.deepEqual([...functionsCalling(['grant_after_unlock('])], ['sesame-app/src/application/lifecycle.rs::unlock_vault_in_state'], 'an unlock other than the master password now counts as a check')
  assert.deepEqual([...functionsCalling(['grant_with_proof(', 'grant_with_password(', 'grant_with_password_in(', 'grant_until(', 'grant_after_unlock('])].sort(), [
    'sesame-app/src/application/lifecycle.rs::unlock_vault_in_state',
    'sesame-app/src/application/recovery_replacement.rs::complete_recovery_replacement_in_state',
    'sesame-app/src/test_support.rs::grant',
    'src/commands/release.rs::grant_presence',
  ], 'a new path grants the check, so the line on what counts as a check needs the same review')
  assert.deepEqual([...functionsCalling(['Grant {'])].sort(), [
    'sesame-app/src/release.rs::grant_after_unlock',
    'sesame-app/src/release.rs::grant_checked',
    'sesame-app/src/release.rs::grant_until',
    'sesame-app/src/release.rs::grant_with_password',
    'sesame-app/src/release.rs::grant_with_proof',
    'sesame-app/src/release.rs::none',
  ], 'a new place builds a grant, so the line on what counts as a check needs the same review')
  assert.deepEqual([...functionsCalling(['.clear_burst('])].sort(), [
    'sesame-app/src/release.rs::grant_checked',
    'sesame-app/src/release.rs::grant_with_password',
    'sesame-app/src/release.rs::grant_with_proof',
  ], 'the read count is reset somewhere other than a master password entry')
  assert.match(release, /fn ending_a_grant_keeps_the_read_count\(\)/, 'nothing shows that ending a grant keeps the read count')
  assert.match(release, /fn a_tripped_burst_stays_tripped_after_every_read_ages_out\(\)/, 'nothing shows that a tripped read count does not wear off by itself')
  const inRelease = (needle) => [...functionsCalling([needle])].filter((key) => key.startsWith('sesame-app/src/release.rs::')).sort()
  assert.deepEqual(inRelease('self.burst'), [
    'sesame-app/src/release.rs::check_everyday_release_at',
    'sesame-app/src/release.rs::clear_burst',
    'sesame-app/src/release.rs::require_everyday_release_at',
  ], 'the read count is read or changed from a new place, so check that only a master password entry or an unlock resets it')
  assert.deepEqual(inRelease('.tripped'), [
    'sesame-app/src/release.rs::clear',
    'sesame-app/src/release.rs::record_read_at',
    'sesame-app/src/release.rs::reset_if_new_generation',
    'sesame-app/src/release.rs::would_trip',
  ], 'a new place reads or sets whether the read count is tripped')
  assert.deepEqual(inRelease('.timestamps'), [
    'sesame-app/src/release.rs::clear',
    'sesame-app/src/release.rs::prune',
    'sesame-app/src/release.rs::record_read_at',
    'sesame-app/src/release.rs::reset_if_new_generation',
    'sesame-app/src/release.rs::would_trip',
  ], 'a new place reads or changes the recorded reads')
  assert.deepEqual(inRelease('self.strict_secret_presence.'), [
    'sesame-app/src/release.rs::set_strict_secret_presence',
    'sesame-app/src/release.rs::strict_secret_presence',
  ], 'strict mode is read or written outside its getter and setter, so check that turning it off still needs the master password')
  assert.match(release, /fn a_grant_ends_when_it_was_set_to_however_often_it_is_used\(\)/, 'nothing shows that using a grant does not extend it')
  assert.doesNotMatch(withoutTestItems(lexRust(release)), /\bexpires_at\s*=(?!=)|\.expires_at\s*\+=/, 'a grant expiry is changed after the grant is made')
  assert.deepEqual([...functionsCalling(['.set_strict_secret_presence('])].sort(), [
    'src/adapters/platform/desktop_settings.rs::load_presence_settings',
    'src/adapters/platform/desktop_settings.rs::set_require_password_for_secrets_at',
  ], 'strict mode is switched from a new place, so check that turning it off still needs the master password')
  const grants = [...withoutTestItems(lexRust(release)).matchAll(/\bGrant \{([^}]*)\}/g)].map(([, fields]) => fields.replace(/\s+/g, ' ').trim())
  assert.deepEqual(grants, [
    'epoch: u64, expires_at: Instant, password_checked_at: Option<Instant>,',
    'epoch, expires_at: now + PRESENCE_TTL, password_checked_at: Some(now),',
    'epoch, expires_at: now + PRESENCE_TTL, password_checked_at: Some(now),',
    'epoch, expires_at: now + PRESENCE_TTL, password_checked_at: Some(now),',
    'epoch, expires_at: Instant::now() + PRESENCE_TTL, password_checked_at: None,',
    'epoch, expires_at, password_checked_at: Some(Instant::now()),',
  ], `a grant now lasts other than ${grantMinutes} minutes or records the password differently`)
  const readHelpers = [
    'sesame-app/src/application/release.rs::check_secret_read_presence',
    'sesame-app/src/application/release.rs::require_secret_read_presence',
    'sesame-app/src/application/release.rs::require_secret_read_presence_in_session',
    'sesame-app/src/release.rs::check_everyday_release',
    'sesame-app/src/release.rs::require_everyday_release',
  ]
  assert.deepEqual([...functionsCalling(readNeedles)].filter((caller) => !readHelpers.includes(caller)).sort(), [
    'src/adapters/platform/autotype.rs::login_credentials',
    'sesame-app/src/application/breach_scan.rs::targets_in_session',
    'sesame-app/src/application/logins.rs::reveal_login_secret_in_state',
    'sesame-app/src/application/logins.rs::save_login_in_state',
    'sesame-app/src/application/quick_access.rs::quick_access_field_in_state',
    'sesame-app/src/application/record_writes.rs::save_record_in_state',
    'sesame-app/src/application/reveal.rs::item_field_in_state',
    'src/commands/release.rs::check_release_presence',
  ].sort(), 'a path gained or lost the secret read count, so the read lines in SECURITY.md need the same change')
  const fills = functionsCalling(gateNeedles)
  for (const file of ['sesame-app/src/application/browser_fill.rs', 'sesame-app/src/application/browser_replies.rs', 'sesame-app/src/application/pending_changes.rs', 'src/browser_fill.rs']) {
    assert.ok(![...fills].some((caller) => caller.startsWith(`${file}::`)), `${file} now takes a presence check, so the browser fill line is out of date`)
  }
})

test('the strict mode setting promises only what strict mode gates', () => {
  const reads = policyBullet('By default, after you unlock')
  const covered = policyBullet('The secrets the setting covers')
  const settings = read('src', 'lib', 'ui', 'SecuritySettings.svelte')
  const row = settings.match(/<strong>(Ask for master password[^<]*)<\/strong><p>([^<]*)<\/p>/)
  assert.ok(row, 'the strict mode row is missing from the Security settings')
  const [, label, description] = row
  assert.ok(settings.includes(`aria-label="${label}"`), 'the strict mode switch is named differently from its row')
  assert.ok(reads.includes(`The setting "${label}" makes those reads need a master password check from the last two minutes instead, and turning it off needs the master password`))
  const setter = read('src-tauri', 'src', 'adapters', 'platform', 'desktop_settings.rs')
  assert.match(setter, /\.ok_or_else\(\|\| "Enter your master password to turn this off\."\.to_string\(\)\)\?;\s*presence\.verify_password_and_commit_in\(state, secret, \|\| \{\s*persist\(\)\?;\s*presence\.set_strict_secret_presence\(false\);/, 'turning strict mode off no longer needs the master password')
  const notices = read('src', 'lib', 'controllers', 'settings-controller.ts')
  assert.doesNotMatch(notices, /saved secrets|until the vault locks/, 'a strict mode notice promises more or less than strict mode does')
  assert.ok(notices.includes(`feedback.showNotice('Extra password check enabled', 'Showing, copying or auto-typing a password or hidden field now needs your master password from the last two minutes.')`), 'the strict mode notice changed, so check it against SECURITY.md')
  assert.ok(notices.includes(`feedback.showNotice('Extra password check turned off', 'Sesame asks again after many reads in a short time.')`), 'the strict mode off notice changed, so check it against SECURITY.md')
  assert.doesNotMatch(description, /secrets/i, 'the strict mode description covers every secret, one-time codes included')
  assert.match(description, /One-time codes still show/)
  assert.ok(covered.includes('Login one-time codes, login notes and the text of secure notes you have not locked show without the check'))
  assert.ok(covered.includes('Document attachments are not covered either, and saving one to a file needs no check'))
  assert.deepEqual([...functionsCalling(['attachment_for_save('])], ['src/commands/documents.rs::save_document_attachment'], 'an attachment is saved through a new path')
  assert.ok(covered.includes("They stay in Sesame's native code until"))
  const handoffs = Object.fromEntries(['secret_value(', 'field_value(', 'redact(', 'redacted_view('].map((needle) => [needle, [...functionsCalling([needle])].sort()]))
  assert.deepEqual(handoffs, {
    'secret_value(': ['sesame-app/src/application/reveal.rs::field_value', 'sesame-core/src/secret_fields.rs::SecretSlots::keep_secrets'],
    'field_value(': ['sesame-app/src/application/reveal.rs::item_field_in_state', 'sesame-app/src/application/reveal.rs::terminal_field'],
    'redact(': ['sesame-app/src/application/cli_requests.rs::described_fields', 'sesame-app/src/application/records.rs::redacted_view'],
    'redacted_view(': ['sesame-app/src/application/records.rs::record_view_in_state'],
  }, 'a covered secret reaches the window or the terminal through a new path, or a record view stopped hiding them')
  assert.ok(![...functionsCalling(gateNeedles)].some((caller) => caller.startsWith('src/commands/documents.rs::') || caller.startsWith('sesame-app/src/application/document_attachments.rs::')), 'saving an attachment now takes a check')
  const logins = read('src-tauri', 'sesame-app', 'src', 'application', 'logins.rs')
  for (const name of ['totp_codes_in_state', 'refresh_totp_in_state', 'copy_totp_code_in_state']) {
    assert.match(logins, new RegExp(`pub fn ${name}\\(`), `${name} is gone, so the policy line about one-time codes needs a new source`)
  }
  const gates = functionsCalling(gateNeedles)
  for (const name of ['totp_codes_in_state', 'refresh_totp_in_state', 'copy_totp_code_in_state']) {
    assert.ok(!gates.has(`sesame-app/src/application/logins.rs::${name}`), 'one-time codes now need a check')
  }
})

test('the security policy names the secrets the read count covers', () => {
  const covered = policyBullet('The secrets the setting covers')
  const always = policyBullet('A master password check covers the next')
  const slots = read('src-tauri', 'sesame-core', 'src', 'secret_fields.rs')
  const visited = {}
  for (const [, kind, block] of slots.matchAll(/^impl SecretSlots for (\w+) \{\n([\s\S]*?)^\}$/gm)) {
    if (kind === 'TaggedItem') continue
    const visits = block.match(/fn visit_secrets[\s\S]*?\n {4}\}/)
    assert.ok(visits, `${kind} has no visit_secrets`)
    visited[kind] = [...visits[0].matchAll(/visit\("([A-Za-z]+)"|visit_(custom_fields|legacy)\(/g)].map(([, slot, helper]) => slot ?? helper).sort()
  }
  const named = {
    VaultEntry: { password: 'login passwords', custom_fields: 'secret custom fields', legacy: 'secret custom fields' },
    Identity: { legacy: 'secret custom fields' },
    SecureNote: { content: 'reading a locked note', legacy: 'secret custom field of any note' },
    Card: { number: 'card numbers', securityCode: 'security codes', legacy: 'secret custom fields' },
    WifiNetwork: { password: 'Wi-Fi passwords' },
    SshKey: { privateKey: 'SSH keys', passphrase: 'passphrases' },
    SoftwareLicense: { licenseKey: 'licence keys' },
    DocumentMetadata: { documentNumber: 'document numbers' },
    CustomRecord: { custom_fields: 'secret custom fields' },
  }
  assert.deepEqual(Object.keys(visited).sort(), Object.keys(named).sort(), 'a record kind gained or lost its secret slots, so the covered list in SECURITY.md needs the same change')
  for (const [kind, slotsOfKind] of Object.entries(visited)) {
    assert.deepEqual(slotsOfKind, Object.keys(named[kind]).sort(), `${kind} now hides different fields, so the covered list in SECURITY.md needs the same change`)
    for (const [slot, phrase] of Object.entries(named[kind])) {
      const bullet = kind === 'SecureNote' ? always : covered
      assert.ok(bullet.includes(phrase), `the policy does not name ${kind}.${slot} as: ${phrase}`)
    }
  }
  const reveal = read('src-tauri', 'sesame-app', 'src', 'application', 'reveal.rs')
  assert.match(reveal, /TaggedItem::Login\(entry\) if field == BACKUP_CODES/, 'backup codes are no longer read through the gated field path')
  assert.ok(covered.includes('login passwords, backup codes, card numbers'))
  assert.match(reveal, /if kind\.trim\(\) == "secure_note" \{\s*require_release_presence\(state, presence\)\?;/, 'a note field no longer always needs the check')
})

test('the security policy records each limit the project accepts', () => {
  const body = read('.github', 'SECURITY.md').replace(/\s+/g, ' ')
  assert.match(body, /with the vault file it can test PINs offline/)
  assert.match(body, /Restoring a backup onto a device with no vault needs only that backup's own master password or recovery kit/)
  assert.match(body, /You type the master password and PIN into the Sesame window/)

  const core = read('src-tauri', 'sesame-core', 'src', 'lib.rs')
  assert.match(core, /^pub const PAYLOAD_AAD: &\[u8\] = b"sesame:vault-payload:format:\d+:setup:complete";$/m, 'the payload AAD now binds more than the format and setup state')
  assert.match(core, /^pub const PENDING_SETUP_PAYLOAD_AAD: &\[u8\] = b"sesame:vault-payload:format:\d+:setup:pending";$/m, 'the pending setup payload AAD now binds more than the format and setup state')
  assert.match(body, /names only the file format and whether setup finished/)

  const sync = read('src-tauri', 'sesame-sync', 'src', 'canonical.rs')
  const cap = sync.match(/^pub const MAX_CIPHERTEXT_BYTES: u64 = (\d+) \* 1024 \* 1024;$/m)
  assert.ok(cap, 'the Sync size cap is not a whole number of MiB')
  assert.ok(body.includes(`Sesame Sync accepts a vault of up to ${cap[1]} MiB once it is encrypted`))
  const syncWindow = read('src', 'lib', 'controllers', 'sync-controller.ts')
  assert.match(syncWindow, /^const BACKOFF_MAX_MS = 30 \* 60 \* 1000$/m)
  assert.match(syncWindow, /^const RECHECK_MS = BACKOFF_MAX_MS$/m)
  assert.match(syncWindow, /const RECHECKABLE_HALTS = new Set\(\[[^\]]*'too_large'/)
  assert.match(syncWindow, /const sizeMayHaveChanged = vaultChangedSinceRun && current\.coordinator\.halt === 'too_large'/)
  assert.match(syncWindow, /^const BACKGROUND_INTERVAL_MS = 5 \* 60 \* 1000$/m)
  assert.ok(body.includes('While the vault is unlocked, Sync tries again when it changes, when you unlock it and about every 30 minutes'))
  assert.match(syncWindow, /startBackground\(\) \{\s*const backgroundGeneration = \+\+generation\s*recheckOnStart = true/, 'Sync no longer tries again when you unlock')
  assert.match(read('src', 'App.svelte'), /\$: if \(\$vault\.status\.unlocked\) \{\s*stopSyncBackground \?\?= syncController\.startBackground\(\)\s*\} else if \(stopSyncBackground\) \{\s*stopSyncBackground\(\)/, 'background Sync no longer starts on unlock and stops on lock, so the Sync size line is out of date')
  assert.match(syncWindow, /const recheck = \(recheckOnStart && !stoppedHere\) \|\| recheckDue/, 'the start recheck no longer runs')
  const historyRules = read('src-tauri', 'sesame-core', 'src', 'history.rs')
  assert.match(historyRules, /^pub const HISTORY_RETENTION_SECONDS: u64 = 30 \* 24 \* 60 \* 60;$/m)
  assert.ok(body.includes('Deleted items and earlier versions of items count toward the size until they leave the trash or the history. Entries older than 30 days leave only the next time Sesame changes the trash or keeps an earlier version, so they can keep counting until then.'))
  assert.deepEqual([...functionsCalling(['prune_expired_trash('])].sort(), ['sesame-core/src/trash.rs::delete_trashed_item', 'sesame-core/src/trash.rs::restore_item', 'sesame-core/src/trash.rs::trash_item'], 'expired trash is now dropped somewhere else, so check the Sync size line in SECURITY.md')
  assert.deepEqual([...functionsCalling(['prune_expired_history('])].sort(), ['sesame-core/src/history.rs::capture_history_for_operation'], 'expired history is now dropped somewhere else, so check the Sync size line in SECURITY.md')
  assert.match(read('src-tauri', 'sesame-core', 'src', 'trash.rs'), /^pub const TRASH_RETENTION_SECONDS: u64 = 30 \* 24 \* 60 \* 60;$/m)

  const comparison = read('src-tauri', 'sesame-core', 'src', 'snapshot.rs')
  for (const field of ['field("password", "Password", true', 'field("totp", "2FA secret", true', 'field("backupCodes", "Backup codes", true', 'custom_fields_comparison(group)']) {
    assert.ok(comparison.includes(field), `the merge comparison no longer compares ${field}, so check the merge line in SECURITY.md`)
  }
  assert.ok(body.includes('Merging duplicate logins compares any two logins and shows whether their passwords, 2FA secrets, backup codes or custom fields differ. Someone at an unlocked window can save a login with a guessed value and compare it with another login to learn whether the guess is right. Each such save counts as one read, so this is limited by the same count as showing a password.'))

  const owners = new Set(read('.github', 'CODEOWNERS').split('\n')
    .filter((line) => line.trim() && !line.trim().startsWith('#'))
    .flatMap((line) => line.trim().split(/\s+/).slice(1)))
  assert.equal(owners.size, 1, 'CODEOWNERS names more than one owner, so the single owner line is out of date')
  assert.match(read('.github', 'CODEOWNERS'), /^\* @\S+$/m, 'CODEOWNERS no longer has a rule for every path')
  assert.match(body, /Sesame has one maintainer, who is the single code owner of every path in this repository/)

  const signingPlaces = [
    ...readdirSync(join(root, '.github', 'workflows')).map((name) => read('.github', 'workflows', name)),
    ...readdirSync(join(root, 'src-tauri')).filter((name) => /^tauri.*\.json$/.test(name)).map((name) => read('src-tauri', name)),
  ].join('\n')
  assert.doesNotMatch(signingPlaces, /signtool|AzureSignTool|Set-AuthenticodeSignature|trusted-signing|artifact-signing|jsign|osslsigncode|signpath|signCommand|certificateThumbprint|timestampUrl|digestAlgorithm/i, 'Windows builds are now signed with Authenticode, so the unsigned Windows line is out of date')
  assert.match(body, /Windows installers and updates carry no Authenticode signature/)
  assert.match(body, /usesesame\.app\/releases explains how to check it/)

  assert.match(read('src-tauri', 'sesame-core', 'src', 'storage.rs'), /fn recovery_setup_restarts_only_while_the_vault_is_unfinished_and_empty\(\)/)
  const kit = policyBullet('A lost recovery kit cannot be recovered')
  const storage = read('src-tauri', 'sesame-core', 'src', 'storage.rs')
  const delay = storage.match(/^pub const RECOVERY_REPLACEMENT_DELAY_SECS: u64 = (\d+) \* 60 \* 60;$/m)
  assert.ok(delay, 'the recovery kit wait is no longer a whole number of hours')
  const settingsKit = `Settings issues a new one with the master password after a ${delay[1]}-hour wait`
  const passwordKit = 'changing the master password'
  const setupKit = 'recovery setup while a new vault has not finished it'
  const syncKit = (action) => ({ action, asks: 'in Sync, which ask for the master password' })
  const kitMakers = {
    'sesame-app/src/application/recovery_replacement.rs::complete_recovery_replacement_in_state': settingsKit,
    'sesame-core/src/storage.rs::replace_recovery_kit_for_session': settingsKit,
    'sesame-core/src/storage.rs::rotate_master_password_for_session': passwordKit,
    'sesame-app/src/application/unlock.rs::change_master_password_with': passwordKit,
    'sesame-app/src/application/sync.rs::prepare_key_change_in_state': syncKit('Change vault key'),
    'sesame-app/src/application/sync_transfer.rs::adopt_journal_key_in_state': syncKit('Change vault key'),
    'sesame-app/src/application/sync_transfer.rs::rekey_without_in_state': syncKit('removing a device'),
    'sesame-app/src/application/sync_join.rs::complete_join': syncKit('joining a synced vault'),
    'sesame-app/src/application/sync_adopt.rs::finish_adoption_in_state': syncKit('joining a synced vault'),
    'sesame-app/src/application/sync_transfer.rs::take_new_key_checked': syncKit('taking a new vault key from another device'),
    'sesame-core/src/storage.rs::resume_recovery_setup_for_session': setupKit,
    'sesame-app/src/application/unlock.rs::resume_recovery_setup_in_state': setupKit,
  }
  const kitHelpers = [
    'sesame-app/src/application/sync.rs::prepare_recovery',
    'sesame-app/src/application/sync_adopt.rs::seal',
    'sesame-app/src/application/sync_adopt.rs::adopt_with',
    'sesame-core/src/key_proof.rs::NewKeyWraps::derive',
    'sesame-core/src/key_proof.rs::generate',
  ]
  const firstKit = ['sesame-core/src/api.rs::create_vault']
  const madeKits = [...functionsCalling(['generate_recovery_kit(', 'prepare_recovery(', 'NewRecoveryKit::generate(', 'NewKeyWraps::derive(', 'AdoptionWraps::seal(', 'adopt_with(', 'replace_recovery_kit_for_session(', 'rotate_master_password_for_session(', 'resume_recovery_setup_for_session('])]
    .filter((caller) => !kitHelpers.includes(caller) && !firstKit.includes(caller))
    .sort()
  assert.deepEqual(madeKits, Object.keys(kitMakers).sort(), 'a path gained or lost a new recovery kit, so the recovery kit line in SECURITY.md needs the same change')
  const syncLine = kit.slice(kit.indexOf('- Change vault key'))
  for (const phrase of new Set(Object.values(kitMakers))) {
    if (typeof phrase === 'string') assert.ok(kit.includes(phrase), `the recovery kit line does not name: ${phrase}`)
    else assert.ok(syncLine.includes(phrase.action) && syncLine.includes(phrase.asks), `the Sync kit line does not name: ${phrase.action}`)
  }
  assert.match(storage, /recovery_kit\.ok_or\("Enter your recovery kit to change the master password\."\)\?;/, 'changing the master password no longer asks for the current kit')
  const proofs = functionsCalling(['master_password_proof('])
  for (const caller of ['sesame-app/src/application/sync.rs::prepare_key_change_in_state', 'sesame-app/src/application/sync_transfer.rs::take_new_key_checked', 'sesame-app/src/application/sync_transfer.rs::rekey_without_in_state', 'sesame-app/src/application/sync_transfer.rs::adopt_journal_key_in_state', 'sesame-app/src/application/sync_adopt.rs::finish_adoption_in_state']) {
    assert.ok(proofs.has(caller), `${caller} no longer asks for the master password`)
  }
  assert.ok(functionsCalling(['verify_master_password_now_in_state(']).has('sesame-app/src/application/sync_join.rs::join_preflight_in_state'), 'joining no longer asks for the master password')
  const setup = policyBullet('While a new vault has not finished recovery setup')
  assert.ok(setup.includes('The new kit replaces the earlier one, which stops working'))
  assert.match(body, /While a new vault has not finished recovery setup and holds no items/)
  assert.match(read('src-tauri', 'sesame-app', 'src', 'application', 'unlock.rs'), /pub fn resume_recovery_setup_in_state\(state: &VaultState\)/, 'resuming recovery setup now takes a presence check, so the recovery setup line is out of date')
  assert.ok(!functionsCalling(gateNeedles).has('sesame-app/src/application/unlock.rs::resume_recovery_setup_in_state'), 'resuming recovery setup now needs a check')

  const history = read('src-tauri', 'sesame-core', 'src', 'history.rs')
  const versions = history.match(/^pub const MAX_VERSIONS_PER_ITEM: usize = (\d+);$/m)
  const retention = history.match(/^pub const HISTORY_RETENTION_SECONDS: u64 = (\d+) \* 24 \* 60 \* 60;$/m)
  assert.ok(versions && retention, 'the history limits are no longer plain constants')
  assert.ok(body.includes(`Sesame keeps up to ${versions[1]} earlier versions of each item for ${retention[1]} days`))
  assert.ok(body.includes(`Saving an item more than ${versions[1]} times can remove its earlier versions`))
  const autotype = read('src-tauri', 'src', 'adapters', 'platform', 'autotype.rs')
  assert.match(autotype, /let TaggedItem::Login\(entry\) = &\*item else \{[\s\S]*?Zeroizing::new\(entry\.username\.clone\(\)\),\s*Zeroizing::new\(entry\.password\.clone\(\)\),/, 'auto-type now types more than a login, so the covered secrets line is out of date')
  assert.ok(body.includes("Auto-type types only a login's username and password, and the setting covers that password"))

  const relation = read('src-tauri', 'sesame-core', 'src', 'snapshot.rs')
  const contentsMatch = relation.match(/^pub fn entry_contents_match\([\s\S]*?^\}$/m)
  assert.ok(contentsMatch, 'entry_contents_match is gone, so the import line needs a new source')
  assert.match(contentsMatch[0], /&& left\.password == right\.password/, 'the import preview no longer compares passwords, so the import line is out of date')
  for (const field of ['totp', 'backup_codes', 'custom_fields']) {
    assert.ok(contentsMatch[0].includes(`left.${field}`), `the import match no longer compares ${field}, so the import line is out of date`)
  }
  assert.ok(policyBullet('The import preview counts').includes('The row must also match that login\'s 2FA secret, backup codes and secret custom fields, so this works only for a login without them or when those values are known'))
  const relationFn = relation.match(/^pub fn existing_import_relation\([\s\S]*?^\}$/m)
  assert.ok(relationFn && relationFn[0].includes('entry_contents_match(entry, imported)'), 'the import relation no longer uses an exact match')
  const imports = read('src-tauri', 'sesame-app', 'src', 'application', 'imports.rs')
  assert.match(imports, /match existing_import_relation\(entry, &existing_by_key\) \{\s*ExistingImportRelation::ExactDuplicate => exact_duplicates \+= 1,/, 'the import preview no longer counts exact matches')
  assert.match(body, /The import preview counts the rows in a file that match a saved login exactly, password included/)
  assert.match(read('src-tauri', 'sesame-core', 'src', 'snapshot.rs'), /let reused = !entry\.password\.is_empty\(\)/, 'the window no longer learns which passwords are reused, so the save line is out of date')
  assert.ok(policyBullet('Saving a login shows whether its password matches').includes('Someone at an unlocked window can save a login with a guessed password and see whether another login turns reused. Each such save counts as one read, so this is limited by the same count as showing a password'))
})

test('every command the window can call is listed with whether it reaches a check', () => {
  const lib = withoutTestItems(lexRust(read('src-tauri', 'src', 'lib.rs')))
  assert.match(lib, /macro_rules! sesame_handler \{\s*\(\) => \{\s*sesame_invoke_handler!\[\]\s*\};\s*\}/, 'the shipped handler now adds commands of its own')
  const start = lib.indexOf('generate_handler![')
  assert.ok(start >= 0, 'the command list moved')
  const registered = lib.slice(start + 'generate_handler!['.length, lib.indexOf(']', start))
    .split(',')
    .map((entry) => entry.trim())
    .filter((entry) => /^[A-Za-z_][\w:]*$/.test(entry))
    .map((entry) => entry.split('::').at(-1))
  assert.equal(new Set(registered).size, registered.length, 'a command is registered twice')
  const recordRoles = { get_fn: 'record_view_in_state', save_fn: 'save_record_in_state', delete_fn: 'delete_record_in_state' }
  const recordMacro = read('src-tauri', 'src', 'commands', 'record_commands.rs')
  for (const callee of Object.values(recordRoles)) assert.ok(recordMacro.includes(`crate::application::${callee === 'record_view_in_state' ? 'records' : 'record_writes'}::${callee}`), `the record command macro no longer calls ${callee}`)
  const recordCommands = new Map()
  const commandsDir = join(root, 'src-tauri', 'src', 'commands')
  for (const name of readdirSync(commandsDir).filter((file) => file.endsWith('.rs'))) {
    for (const [, block] of lexRust(readFileSync(join(commandsDir, name), 'utf8')).matchAll(/impl_record_commands!\s*\{([\s\S]*?)\n\}/g)) {
      for (const [role, callee] of Object.entries(recordRoles)) {
        const value = new RegExp(`${role}:\\s*([A-Za-z_]\\w*)`).exec(block)
        if (value) recordCommands.set(value[1], callee)
      }
    }
  }
  const { reached, byName } = reaching([...functionsCalling([...gateNeedles, ...passwordNeedles])])
  const asks = (command) => {
    const keys = (byName.get(command) ?? []).filter((key) => key.startsWith('src/'))
    if (keys.length) return keys.every((key) => reached.has(key))
    const callee = recordCommands.get(command)
    assert.ok(callee, `${command} is registered but the scan cannot find it`)
    const targets = byName.get(callee) ?? []
    return targets.length > 0 && targets.every((key) => reached.has(key))
  }
  const inventory = JSON.parse(read('tools', 'desktop-commands.json'))
  const found = { asks: registered.filter(asks).sort(), noCheck: registered.filter((command) => !asks(command)).sort() }
  assert.deepEqual(found.asks, [...inventory.asks].sort(), 'a command gained or lost a check, so update tools/desktop-commands.json and the lists in SECURITY.md')
  assert.deepEqual(found.noCheck, [...inventory.noCheck].sort(), 'a command was added or removed, or no longer reaches a check, so decide whether it hands out a covered secret, then update tools/desktop-commands.json')
  const secretFields = ['password', 'content', 'number', 'security_code', 'private_key', 'passphrase', 'license_key', 'document_number', 'custom_fields', 'legacy_fields', 'backup_codes']
  const roots = new Map(found.noCheck.map((command) => {
    const keys = (byName.get(command) ?? []).filter((key) => key.startsWith('src/'))
    return [command, keys.length ? keys : byName.get(recordCommands.get(command)) ?? []]
  }))
  const reads = Object.fromEntries([...fieldReads(roots, secretFields)].filter(([, fields]) => fields.length > 0).sort(([a], [b]) => a.localeCompare(b)))
  assert.deepEqual(reads, inventory.readsSecretFields, 'a command that needs no check now reads a secret field, or no longer reads one, so make sure it does not hand that secret to the window, then update readsSecretFields in tools/desktop-commands.json')
  assert.ok(policyBullet('The secrets the setting covers').includes("They stay in Sesame's native code until"))
  for (const [file, name] of [[['src-tauri', 'sesame-app', 'src', 'application', 'tests.rs'], 'a_redacted_view_names_the_secrets_and_carries_none'], [['src-tauri', 'sesame-app', 'src', 'application', 'tests.rs'], 'a_record_view_redacts_each_kinds_secret_slots'], [['src-tauri', 'sesame-app', 'src', 'application', 'tests.rs'], 'the_list_search_and_preview_views_carry_no_covered_secret'], [['src-tauri', 'sesame-core', 'src', 'secret_fields.rs'], 'every_item_kind_redacts_to_a_form_without_the_canary']]) {
    assert.match(read(...file), new RegExp(`fn ${name}\\(\\)`), `${name} is gone, so nothing shows that the views carry no covered secret`)
  }
})

test('the security policy names every action that always needs the master password check', () => {
  const grant = policyBullet('A master password check covers the next')
  const exports = 'exporting a backup, CSV or JSON file'
  const listed = {
    'sesame-app/src/application/backups.rs::export_backup_in_state': exports,
    'sesame-app/src/application/backups.rs::export_vault_csv_in_state': exports,
    'sesame-app/src/application/backups.rs::export_vault_json_in_state': exports,
    'sesame-app/src/application/backups.rs::export_recovery_kit_in_state': 'saving the recovery kit',
    'sesame-app/src/application/backups.rs::restore_backup_in_state': 'restoring a backup over an open vault',
    'sesame-app/src/application/recovery_replacement.rs::begin_recovery_replacement_request_in_state': 'requesting a new recovery kit',
    'sesame-app/src/application/recovery_replacement.rs::begin_recovery_replacement_completion_in_state': 'getting it after the wait',
    'sesame-app/src/application/reveal.rs::item_field_in_state': 'reading a locked note or a secret custom field of any note',
    'sesame-app/src/application/record_writes.rs::set_secure_note_lock_in_state': "removing a note's lock",
    'sesame-app/src/application/release_record.rs::set_release_record_retention_in_state': 'shortening or clearing the Activity list',
    'sesame-app/src/application/release_record.rs::clear_release_record_in_state': 'shortening or clearing the Activity list',
    'src/adapters/platform/desktop_settings.rs::set_website_icons_enabled_at': 'turning on website icons',
    'sesame-app/src/application/history.rs::empty_trash_in_state': 'emptying the trash',
    'sesame-app/src/application/history.rs::delete_trashed_item_in_state': 'deleting a trashed item for good',
    'sesame-app/src/application/logins.rs::merge_duplicate_logins_in_state': 'merging duplicate logins',
    'sesame-app/src/application/record_writes.rs::remove_document_attachment_in_state': 'removing a document attachment',
    'sesame-app/src/application/sync_recovery.rs::restore_conflict_backup_in_state': 'restoring a Sync recovery copy',
    'sesame-app/src/application/sync_transfer.rs::resolve_checked': 'keeping one version in a Sync conflict',
    'sesame-app/src/application/imports.rs::commit_import_in_state': 'importing a file that holds passwords, 2FA secrets or other secrets',
    'sesame-app/src/application/reveal.rs::terminal_field': 'a hidden value the `sesame` command asks for',
    'sesame-app/src/application/cli_requests.rs::answer': 'a hidden value the `sesame` command asks for',
    'sesame-app/src/application/cli_requests.rs::release_hidden': 'a hidden value the `sesame` command asks for',
    'src/commands/terminal.rs::resolve_terminal_request': 'a hidden value the `sesame` command asks for',
  }
  const gated = [...functionsCalling(alwaysNeedles)]
    .filter((caller) => caller !== 'sesame-app/src/application/release.rs::require_release_presence')
    .sort()
  assert.deepEqual(gated, Object.keys(listed).sort(), 'an action gained or lost the master password check, so the list in SECURITY.md needs the same change')
  const presenceReceivers = [
    'sesame-app/src/application/cli_requests.rs:context.presence',
    'sesame-app/src/application/history.rs:presence',
    'sesame-app/src/application/imports.rs:presence',
    'sesame-app/src/application/logins.rs:presence',
    'sesame-app/src/application/record_writes.rs:presence',
    'sesame-app/src/application/recovery_replacement.rs:presence',
    'sesame-app/src/application/release.rs:presence',
    'sesame-app/src/application/reveal.rs:presence',
    'sesame-app/src/application/sync_recovery.rs:presence',
    'sesame-app/src/application/sync_transfer.rs:presence',
    'sesame-app/src/release.rs:self',
    'src/commands/terminal.rs:presence',
  ]
  const proofReceivers = [
    'sesame-app/src/application/recovery_replacement.rs:proof',
    'sesame-app/src/application/sync.rs:<unknown>',
    'sesame-app/src/application/sync.rs:proof',
    'sesame-core/src/storage.rs:current',
    'sesame-core/src/storage.rs:proof',
    'sesame-core/src/storage.rs:recovery_kit',
    'sesame-core/src/storage.rs:self.master_password',
    'sesame-core/src/storage.rs:self.recovery_kit',
  ]
  const receivers = Object.fromEntries([...receiversOf(['require', 'require_password_since', 'require_everyday_release', 'require_everyday_release_at', 'check_everyday_release', 'check_everyday_release_at']).entries()].sort())
  assert.deepEqual(Object.keys(receivers), [...presenceReceivers, ...proofReceivers].sort(), 'a check is called through a receiver the scan does not know, so add it to the presence or proof list and check that the gate lists still cover it')
  assert.deepEqual(receivers, {
    'sesame-app/src/application/cli_requests.rs:context.presence': 2,
    'sesame-app/src/application/history.rs:presence': 2,
    'sesame-app/src/application/imports.rs:presence': 1,
    'sesame-app/src/application/logins.rs:presence': 1,
    'sesame-app/src/application/record_writes.rs:presence': 1,
    'sesame-app/src/application/recovery_replacement.rs:presence': 1,
    'sesame-app/src/application/recovery_replacement.rs:proof': 1,
    'sesame-app/src/application/release.rs:presence': 3,
    'sesame-app/src/application/reveal.rs:presence': 1,
    'sesame-app/src/application/sync.rs:<unknown>': 1,
    'sesame-app/src/application/sync.rs:proof': 1,
    'sesame-app/src/application/sync_recovery.rs:presence': 1,
    'sesame-app/src/application/sync_transfer.rs:presence': 1,
    'sesame-app/src/release.rs:self': 4,
    'sesame-core/src/storage.rs:current': 1,
    'sesame-core/src/storage.rs:proof': 3,
    'sesame-core/src/storage.rs:recovery_kit': 1,
    'sesame-core/src/storage.rs:self.master_password': 1,
    'sesame-core/src/storage.rs:self.recovery_kit': 1,
    'src/commands/terminal.rs:presence': 1,
  }, 'a check gained or lost a call through a known receiver, so check that the gate lists still cover the new call')
  assert.deepEqual([...functionsCalling(['self.require(', 'self.require_password_since('])].sort(), [
    'sesame-app/src/release.rs::check_everyday_release_at',
    'sesame-app/src/release.rs::require_everyday_release_at',
  ], 'a new presence method checks the grant, so its callers need a place in the gate lists')
  assert.deepEqual(guardProfile([...gateNeedles, ...passwordNeedles, ...strictNeedles]), [
    'check_everyday_release defined sesame-app/src/release.rs::check_everyday_release',
    'check_everyday_release_at defined sesame-app/src/release.rs::check_everyday_release_at',
    'check_secret_read_presence defined sesame-app/src/application/release.rs::check_secret_read_presence',
    'grant_with_password_in defined sesame-app/src/release.rs::grant_with_password_in',
    'grant_with_proof defined sesame-app/src/release.rs::grant_with_proof',
    'master_password defined sesame-core/src/key_proof.rs::master_password',
    'master_password defined sesame-core/src/storage.rs::master_password',
    'master_password_proof defined sesame-app/src/application/sync.rs::master_password_proof',
    'prove_master_password defined sesame-app/src/application/unlock.rs::prove_master_password',
    'prove_pin_revocation defined sesame-core/src/storage.rs::prove_pin_revocation',
    'prove_rotation_credentials defined sesame-core/src/storage.rs::prove_rotation_credentials',
    'recovery_kit defined sesame-core/src/key_proof.rs::recovery_kit',
    'recovery_kit defined sesame-core/src/storage.rs::recovery_kit',
    'recovery_kit defined sesame-sync/src/rekey_journal.rs::recovery_kit',
    'require defined sesame-app/src/release.rs::require',
    'require defined sesame-core/src/key_proof.rs::require',
    'require_everyday_release defined sesame-app/src/release.rs::require_everyday_release',
    'require_everyday_release_at defined sesame-app/src/release.rs::require_everyday_release_at',
    'require_master_password_in_state defined sesame-app/src/application/sync.rs::require_master_password_in_state',
    'require_password_since defined sesame-app/src/release.rs::require_password_since',
    'require_release_presence defined sesame-app/src/application/release.rs::require_release_presence',
    'require_secret_read_presence defined sesame-app/src/application/release.rs::require_secret_read_presence',
    'require_secret_read_presence_in_session defined sesame-app/src/application/release.rs::require_secret_read_presence_in_session',
    'sesame-app/src/application/backups.rs::delete_local_vault_in_state unwrap_key_with_password( top',
    'sesame-app/src/application/backups.rs::export_backup_in_state require_release_presence( top',
    'sesame-app/src/application/backups.rs::export_recovery_kit_in_state require_release_presence( top',
    'sesame-app/src/application/backups.rs::export_vault_csv_in_state require_release_presence( top',
    'sesame-app/src/application/backups.rs::export_vault_json_in_state require_release_presence( top',
    'sesame-app/src/application/backups.rs::restore_backup_in_state require_release_presence( bound Ok( restored )',
    'sesame-app/src/application/backups.rs::restore_backup_in_state require_release_presence( bound Ok( restored )',
    'sesame-app/src/application/backups.rs::restore_backup_in_state require_release_presence( bound match restored {',
    'sesame-app/src/application/backups.rs::restore_backup_in_state require_release_presence( inside let restored = (|secret: Zeroizing<String>| -> VaultResult<RestoreBackupResult> | let current = | if active && session.is_none() | if current.is_some() | let (installed, restored_revision, replaced_revision) = state.apply_lifecycle_replacement(|session| | let (restored_revision, replaced_revision) = match (current, session) | Some(vault)) if vault.opened_in_lock_generation() == generation => | None) if !destination.exists() => | _ => | if installed.pin_unlock_available | else | Ok(RestoreBackupResult',
    'sesame-app/src/application/breach_scan.rs::start_breach_scan_in_state return Ok(BreachScanStart { epoch, run: None',
    'sesame-app/src/application/breach_scan.rs::start_breach_scan_in_state targets_in_session( top',
    'sesame-app/src/application/breach_scan.rs::targets_in_session require_secret_read_presence_in_session( top',
    'sesame-app/src/application/cli_requests.rs::answer presence.require( result .is_err',
    'sesame-app/src/application/cli_requests.rs::answer presence.require( top',
    'sesame-app/src/application/cli_requests.rs::release release_hidden( inside match command | CliCommand::List => | CliCommand::Get |  => | let fields = with_session(context.vault, epoch, |session| | let wire: Vec<CliField> = fields .iter() .filter(|field| field.present) .map(|field| CliField | name: field.name.clone(), hidden: field.hidden, value: if field.hidden | else | let reply = CliReply::item( request_id, CliItemSummary | if !reply.fits_one_frame() | CliCommand::Get |  => | let picked = with_session(context.vault, epoch, |session| | if field.hidden | let released = TerminalRelease | if *copy | if !reply.fits_one_frame() | match picked | Picked::Frames(frames) => | Picked::Hidden(key) => | CliCommand::Totp |  => | with_session(context.vault, epoch, |session| | if *copy | record_terminal_release_in( context.vault, session, TerminalRelease | record_terminal_release_in( context.vault, session, TerminalRelease',
    'sesame-app/src/application/cli_requests.rs::release return Ok(Picked::Frames(vec![CliReply::copied( request_id, Some(seconds), )]))',
    'sesame-app/src/application/cli_requests.rs::release return Ok(Picked::Hidden(field.key.clone()))',
    'sesame-app/src/application/cli_requests.rs::release_hidden .require_password_since( inside if let Some(since) = freshness.password_since',
    'sesame-app/src/application/cli_requests.rs::release_hidden return Ok(vec![CliReply::copied(request_id, Some(seconds))])',
    'sesame-app/src/application/cli_requests.rs::release_hidden terminal_copy_item_field_in_state( inside if copy',
    'sesame-app/src/application/cli_requests.rs::release_hidden terminal_item_field_in_state( top',
    'sesame-app/src/application/history.rs::delete_trashed_item_in_state presence.require( top',
    'sesame-app/src/application/history.rs::empty_trash_in_state presence.require( top',
    'sesame-app/src/application/imports.rs::commit_import_in_state presence.require( inside let (imported, secure_notes, cards, identities, ssh_keys) = | if holds_secrets',
    'sesame-app/src/application/lifecycle.rs::unlock_vault_in_state unwrap_key_with_password( inside let (snapshot, epoch) = unlock_with_derived_key(state, effects, &turn, |file|',
    'sesame-app/src/application/logins.rs::merge_duplicate_logins_in_state presence.require( top',
    'sesame-app/src/application/logins.rs::reveal_login_secret_in_state require_secret_read_presence_in_session( top',
    'sesame-app/src/application/logins.rs::save_login_in_state require_secret_read_presence_in_session( inside if supplies_secret',
    'sesame-app/src/application/quick_access.rs::copy_quick_access_field_in_state quick_access_field_in_state( top',
    'sesame-app/src/application/quick_access.rs::quick_access_field_in_state require_secret_read_presence_in_session( inside if action.guarded',
    'sesame-app/src/application/record_writes.rs::remove_document_attachment_in_state presence.require( top',
    'sesame-app/src/application/record_writes.rs::save_record_in_state require_secret_read_presence_in_session( inside if let Some(mut previous) = previous | if let Some(extra_carry) = extra_carry | if supplies_a_secret(&mut item)',
    'sesame-app/src/application/record_writes.rs::save_record_in_state require_secret_read_presence_in_session( inside if previous.is_none() && supplies_a_secret(&mut item)',
    'sesame-app/src/application/record_writes.rs::set_secure_note_lock_in_state require_release_presence( inside if !locked',
    'sesame-app/src/application/recovery_replacement.rs::begin_recovery_replacement_completion_in_state require_release_presence( top',
    'sesame-app/src/application/recovery_replacement.rs::begin_recovery_replacement_request_in_state presence.require( top',
    'sesame-app/src/application/recovery_replacement.rs::complete_recovery_replacement_in_state SecretProof::master_password( top',
    'sesame-app/src/application/recovery_replacement.rs::complete_recovery_replacement_in_state grant_with_proof( top',
    'sesame-app/src/application/release.rs::check_secret_read_presence check_everyday_release( top',
    'sesame-app/src/application/release.rs::require_release_presence presence.require( top',
    'sesame-app/src/application/release.rs::require_secret_read_presence require_secret_read_presence_in_session( top',
    'sesame-app/src/application/release.rs::require_secret_read_presence_in_session require_everyday_release( top',
    'sesame-app/src/application/release_record.rs::clear_release_record_in_state require_release_presence( top',
    'sesame-app/src/application/release_record.rs::set_release_record_retention_in_state require_release_presence( inside if shorter',
    'sesame-app/src/application/reveal.rs::copy_item_field_in_state item_field_in_state( top',
    'sesame-app/src/application/reveal.rs::item_field_in_state require_release_presence( inside if kind.trim() == | else',
    'sesame-app/src/application/reveal.rs::item_field_in_state require_release_presence( inside if matches!(&item, TaggedItem::SecureNote(note) if note.locked)',
    'sesame-app/src/application/reveal.rs::item_field_in_state require_secret_read_presence_in_session( inside if kind.trim() == | else',
    'sesame-app/src/application/reveal.rs::reveal_item_field_in_state item_field_in_state( top',
    'sesame-app/src/application/reveal.rs::terminal_copy_item_field_in_state terminal_field( inside with_session_at(state, wanted.epoch, |session| | record_terminal_release_in( state, session, TerminalRelease',
    'sesame-app/src/application/reveal.rs::terminal_field presence.require( top',
    'sesame-app/src/application/reveal.rs::terminal_item_field_in_state terminal_field( inside with_session_at(state, wanted.epoch, |session| | if !fits(&value) | record_terminal_release_in( state, session, TerminalRelease',
    'sesame-app/src/application/sync.rs::clear_fork_alarm_in_state require_master_password_in_state( top',
    'sesame-app/src/application/sync.rs::forget_sync_in_state require_master_password_in_state( top',
    'sesame-app/src/application/sync.rs::master_password_proof SecretProof::master_password( top',
    'sesame-app/src/application/sync.rs::prepare_key_change_in_state master_password_proof( top',
    'sesame-app/src/application/sync.rs::require_master_password_in_state master_password_proof( top',
    'sesame-app/src/application/sync.rs::reset_vault_in_state require_master_password_in_state( top',
    'sesame-app/src/application/sync.rs::verify_master_password SecretProof::master_password( top',
    'sesame-app/src/application/sync_adopt.rs::finish_adoption_in_state master_password_proof( top',
    'sesame-app/src/application/sync_join.rs::adopt_join_journal finish_adoption_in_state( inside , pending, |state| store.save_state(state), ||',
    'sesame-app/src/application/sync_join.rs::adopt_join_journal return Ok(SyncAdoptResult { entry_count: adopted.entry_count, revision: adopted.revision, recovery_kit,',
    'sesame-app/src/application/sync_join.rs::complete_join adopt_join_journal( top',
    'sesame-app/src/application/sync_join.rs::join break answer',
    'sesame-app/src/application/sync_join.rs::join complete_join( top',
    'sesame-app/src/application/sync_join.rs::join continue',
    'sesame-app/src/application/sync_join.rs::join_preflight_in_state verify_master_password_now_in_state( top',
    'sesame-app/src/application/sync_join.rs::join_with_code_in_state adopt_join_journal( inside if let Some(pending) = pending | if pending.device_id != identity.device_id | if let Some(journal) = join_journal_for(state, store, &pending)? | return complete_join( state, store, effects, client, &identity, PreparedJoin',
    'sesame-app/src/application/sync_join.rs::join_with_code_in_state complete_join( inside if let Some(pending) = pending | if pending.device_id != identity.device_id | if let Some(journal) = join_journal_for(state, store, &pending)? | return complete_join( state, store, effects, client, &identity, PreparedJoin',
    'sesame-app/src/application/sync_join.rs::join_with_code_in_state join( bound if outcome .is_err',
    'sesame-app/src/application/sync_join.rs::join_with_code_in_state join( bound outcome }',
    'sesame-app/src/application/sync_join.rs::join_with_code_in_state join( result let outcome',
    'sesame-app/src/application/sync_join.rs::join_with_code_in_state join( top',
    'sesame-app/src/application/sync_pairing.rs::pairing_code_in_state master_password_proof( top',
    'sesame-app/src/application/sync_pairing.rs::verify_master_password_now_in_state master_password_proof( top',
    'sesame-app/src/application/sync_recovery.rs::restore_conflict_backup_in_state presence.require( top',
    'sesame-app/src/application/sync_transfer.rs::adopt_journal_key_in_state master_password_proof( top',
    'sesame-app/src/application/sync_transfer.rs::leave_vault_in_state rekey_without_in_state( top',
    'sesame-app/src/application/sync_transfer.rs::rekey_without_in_state master_password_proof( top',
    'sesame-app/src/application/sync_transfer.rs::resolve_checked presence.require( inside let ( opened_in, local_plaintext, remote_authenticated, local_entries, remote_entries, recovery_copies, removed_old_copies, ) = | if remote.header.revision == local.head_revision() || !crate::application::sync::vault_has_local_changes(&local, unlocked)? | let decrypted = unlocked.expose_vault_key(|key| | for (side, revision, payload) in [ ( crate::sync::conflict_backup::Side::ThisDevice, signed_revision(local.head_revision()), local_bytes.as_slice(), ), ( crate::sync::conflict_backup::Side::OtherDevice, signed_revision(remote.header.revision), decrypted.bytes(), ), ] | let names: Vec<String> = written .into_iter() .map(|path|',
    'sesame-app/src/application/sync_transfer.rs::resolve_conflict_in_state resolve_checked( bound if let Err(message) = & result {',
    'sesame-app/src/application/sync_transfer.rs::resolve_conflict_in_state resolve_checked( bound result }',
    'sesame-app/src/application/sync_transfer.rs::resolve_conflict_in_state resolve_checked( result let result',
    'sesame-app/src/application/sync_transfer.rs::resolve_conflict_in_state resolve_checked( top',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_checked adopt_journal_key_in_state( inside match reconcile_key_change(state, store, list, local.activated_epoch)? | KeyChange::Adopt(mut journal) => | if journal.purpose == Purpose::Adoption && refreshed.server.activated_epoch < journal.epoch_after | let digest = journal.package_digest.as_deref().ok_or_else(|| | KeyChange::NotDone => | KeyChange::Proceed =>',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_checked master_password_proof( top',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_in_state take_new_key_checked( bound Ok( taken )',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_in_state take_new_key_checked( bound Ok(mut taken )',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_in_state take_new_key_checked( bound match taken {',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_in_state take_new_key_checked( bound taken .kit_generation',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_in_state take_new_key_checked( result let taken',
    'sesame-app/src/application/sync_transfer.rs::take_new_key_in_state take_new_key_checked( top',
    'sesame-app/src/application/unlock.rs::change_master_password_before_a_key_change_in_state change_master_password_with( top',
    'sesame-app/src/application/unlock.rs::change_master_password_in_state change_master_password_with( top',
    'sesame-app/src/application/unlock.rs::change_master_password_with prove_rotation_credentials( top',
    'sesame-app/src/application/unlock.rs::complete_recovery_setup_in_state SecretProof::recovery_kit( top',
    'sesame-app/src/application/unlock.rs::disable_windows_hello_in_state prove_master_password( top',
    'sesame-app/src/application/unlock.rs::enable_windows_hello_in_state prove_master_password( top',
    'sesame-app/src/application/unlock.rs::prove_master_password SecretProof::master_password( top',
    'sesame-app/src/application/unlock.rs::remove_unlock_pin_in_state prove_pin_revocation( bound drop_unlock_pin_with(session, & proofs )',
    'sesame-app/src/application/unlock.rs::remove_unlock_pin_in_state prove_pin_revocation( bound let backups_remaining = revoke_unlock_pin_with(session, & proofs ,',
    'sesame-app/src/application/unlock.rs::remove_unlock_pin_in_state prove_pin_revocation( inside let proofs = | if !password_opens || !kit_opens | return Err(if password_opens | else',
    'sesame-app/src/application/unlock.rs::set_unlock_pin_in_state prove_master_password( top',
    'sesame-app/src/network/test_server.rs::drop condition #[cfg(any(test, feature = "test-support"))]',
    'sesame-app/src/network/test_server.rs::new condition #[cfg(any(test, feature = "test-support"))]',
    'sesame-app/src/release.rs::check_everyday_release check_everyday_release_at( top',
    'sesame-app/src/release.rs::check_everyday_release_at self.require( inside if self.strict_secret_presence()',
    'sesame-app/src/release.rs::grant_with_password verify_master_password( bound if verified .is_ok',
    'sesame-app/src/release.rs::grant_with_password verify_master_password( bound verified }',
    'sesame-app/src/release.rs::grant_with_password verify_master_password( result let verified',
    'sesame-app/src/release.rs::grant_with_password verify_master_password( top',
    'sesame-app/src/release.rs::require_everyday_release require_everyday_release_at( top',
    'sesame-app/src/release.rs::require_everyday_release_at self.require( inside if self.strict_secret_presence()',
    'sesame-app/src/sync/protection.rs::protect condition #[cfg(any(test, feature = "test-support"))]',
    'sesame-app/src/sync/protection.rs::protect condition #[cfg(not(any(test, feature = "test-support")))]',
    'sesame-app/src/test_support.rs::drop condition #[cfg(any(test, feature = "test-support"))]',
    'sesame-core/src/lib.rs::default condition #[cfg(any(test, feature = "test-util"))]',
    'sesame-core/src/platform/fs.rs::crate::create_private_dir condition #[cfg(not(unix))]',
    'sesame-core/src/platform/fs.rs::crate::create_private_dir condition #[cfg(unix)]',
    'sesame-core/src/platform/fs.rs::crate::open_private_file condition #[cfg(not(unix))]',
    'sesame-core/src/platform/fs.rs::crate::open_private_file condition #[cfg(unix)]',
    'sesame-core/src/platform/fs.rs::crate::replace_file condition #[cfg(not(any(unix, windows)))]',
    'sesame-core/src/platform/fs.rs::crate::replace_file condition #[cfg(unix)]',
    'sesame-core/src/platform/fs.rs::crate::replace_file condition #[cfg(windows)]',
    'sesame-core/src/platform/fs.rs::open_private_append condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/fs.rs::open_private_append condition #[cfg(unix)]',
    'sesame-core/src/platform/fs.rs::open_private_append condition #[cfg(unix)]',
    'sesame-core/src/platform/linux.rs::create_linux_device_key condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::device_key_lookup_settled condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::linux_device_key condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::lookup_linux_device_key condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::lookup_linux_device_key_within condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::lookup_linux_device_key_within_using condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::protect_for_device condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::protect_with_linux_key condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::read_linux_device_key condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::run_linux_device_key_lookup condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::secret_tool_path condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::trusted_binary_in condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::unprotect_for_device condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::unprotect_with_linux_key condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/linux.rs::wait_with_timeout condition #[cfg(target_os = "linux")]',
    'sesame-core/src/platform/mod.rs condition #[cfg(target_os = "linux")] on pub use linux::{ device_protection_available, ensure_device_protection, protect_for_device, unprotect_for_device, };',
    'sesame-core/src/platform/mod.rs condition #[cfg(windows)] on pub use windows::{ device_protection_available, ensure_device_protection, protect_for_device, unprotect_for_device, };',
    'sesame-core/src/platform/mod.rs::protect_for_device condition #[cfg(not(any(windows, target_os = "linux")))]',
    'sesame-core/src/platform/mod.rs::unprotect_for_device condition #[cfg(not(any(windows, target_os = "linux")))]',
    'sesame-core/src/platform/windows.rs::protect_for_device condition #[cfg(windows)]',
    'sesame-core/src/platform/windows.rs::unprotect_for_device condition #[cfg(windows)]',
    'sesame-core/src/storage.rs::complete_recovery_setup_for_session SecretProof::recovery_kit( top',
    'sesame-core/src/storage.rs::prove_pin_revocation SecretProof::master_password( inside Ok(PinRevocationProofs',
    'sesame-core/src/storage.rs::prove_pin_revocation SecretProof::recovery_kit( inside Ok(PinRevocationProofs',
    'sesame-core/src/storage.rs::prove_rotation_credentials SecretProof::master_password( inside if settings.has_recovery() | Ok(RotationProofs | else | Ok(RotationProofs',
    'sesame-core/src/storage.rs::prove_rotation_credentials SecretProof::master_password( inside if settings.has_recovery() | Ok(RotationProofs | else | Ok(RotationProofs',
    'sesame-core/src/storage.rs::prove_rotation_credentials SecretProof::master_password( result )',
    'sesame-core/src/storage.rs::prove_rotation_credentials SecretProof::recovery_kit( inside if settings.has_recovery() | Ok(RotationProofs | else | Ok(RotationProofs',
    'sesame-core/src/storage.rs::replace_recovery_kit_for_session SecretProof::master_password( top',
    'sesame-core/src/storage.rs::rotate_master_password_for_session prove_rotation_credentials( top',
    'sesame-core/src/vault_key.rs::Exposure::drop condition #[cfg(windows)]',
    'sesame-core/src/vault_key.rs::StoredKey::drop condition #[cfg(target_os = "linux")]',
    'sesame-core/src/vault_key.rs::StoredKey::drop condition #[cfg(windows)]',
    'sesame-core/src/vault_key.rs::StoredKey::new condition #[cfg(not(any(windows, target_os = "linux")))]',
    'sesame-core/src/vault_key.rs::StoredKey::new condition #[cfg(target_os = "linux")]',
    'sesame-core/src/vault_key.rs::StoredKey::new condition #[cfg(windows)]',
    'sesame-core/src/vault_key.rs::protect condition #[cfg(windows)]',
    'sesame-core/src/vault_key.rs::release condition #[cfg(target_os = "linux")]',
    'sesame-core/src/windows_hello.rs::KeyHandle::drop condition #[cfg(windows)]',
    'sesame-core/src/windows_hello.rs::ProviderHandle::drop condition #[cfg(windows)]',
    'sesame-core/src/windows_hello.rs::wide condition #[cfg(windows)]',
    'sesame-sync/src/fuzz_entry.rs::device_list condition #[cfg(any(test, fuzzing, feature = "fuzz-entry"))]',
    'sesame-sync/src/rekey_journal.rs condition #[cfg(any(test, feature = "test-util"))] on use zeroize::Zeroize;',
    'sesame-sync/src/rekey_journal.rs::from_legacy condition #[cfg(any(test, feature = "test-util"))]',
    'src/adapters/network/account_api.rs::disconnect_service require_master_password_in_state( top',
    'src/adapters/network/account_api.rs::link_custom_server require_master_password_in_state( top',
    'src/adapters/network/account_api.rs::link_desktop_service require_master_password_in_state( top',
    'src/adapters/platform/autotype.rs::auto_type login_credentials( top',
    'src/adapters/platform/autotype.rs::login_credentials require_secret_read_presence_in_session( top',
    'src/adapters/platform/browser_host/appimage.rs::prepare_directory condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/appimage.rs::replace_file condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/appimage.rs::running_from_appimage condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/appimage.rs::stage_directory condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/appimage.rs::stage_failed condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/appimage.rs::staged_host condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/linux.rs::commit condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/linux.rs::plan condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/linux.rs::unsupported_error condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_host/mod.rs condition #[cfg(not(any(windows, target_os = "linux")))] on use unsupported::{ commit, erase, launch_desktop_app, matches, plan, registry_keys, unsupported_error, verification_failed_code, };',
    'src/adapters/platform/browser_host/mod.rs condition #[cfg(target_os = "linux")] on use linux::{ commit, erase, launch_desktop_app, matches, plan, registry_keys, unsupported_error, verification_failed_code, };',
    'src/adapters/platform/browser_host/mod.rs condition #[cfg(windows)] on use windows::{ commit, erase, launch_desktop_app, matches, plan, registry_keys, unsupported_error, verification_failed_code, };',
    'src/adapters/platform/browser_host/unsupported.rs::commit condition #[cfg(not(any(windows, target_os = "linux")))]',
    'src/adapters/platform/browser_host/unsupported.rs::plan condition #[cfg(not(any(windows, target_os = "linux")))]',
    'src/adapters/platform/browser_host/unsupported.rs::unsupported_error condition #[cfg(not(any(windows, target_os = "linux")))]',
    'src/adapters/platform/browser_host/windows.rs::commit condition #[cfg(windows)]',
    'src/adapters/platform/browser_host/windows.rs::local_data_dir condition #[cfg(windows)]',
    'src/adapters/platform/browser_host/windows.rs::plan condition #[cfg(windows)]',
    'src/adapters/platform/browser_host/windows.rs::unsupported_error condition #[cfg(windows)]',
    'src/adapters/platform/browser_host/windows.rs::wide condition #[cfg(windows)]',
    'src/adapters/platform/browser_host/windows.rs::write_registry_default condition #[cfg(windows)]',
    'src/adapters/platform/browser_pipe/mod.rs condition #[cfg(not(any(windows, target_os = "linux")))] on use zeroize::Zeroizing;',
    'src/adapters/platform/browser_pipe/unix.rs::drop condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/browser_pipe/windows.rs::LocalAllocation::drop condition #[cfg(windows)]',
    'src/adapters/platform/browser_pipe/windows.rs::OpenConnection::drop condition #[cfg(windows)]',
    'src/adapters/platform/browser_pipe/windows.rs::OwnedHandle::drop condition #[cfg(windows)]',
    'src/adapters/platform/browser_pipe/windows.rs::new condition #[cfg(windows)]',
    'src/adapters/platform/browser_pipe/windows.rs::wide condition #[cfg(windows)]',
    'src/adapters/platform/clipboard.rs::crate::read_clipboard_text condition #[cfg(any(windows, target_os = "linux"))]',
    'src/adapters/platform/clipboard.rs::crate::read_clipboard_text condition #[cfg(not(any(windows, target_os = "linux")))]',
    'src/adapters/platform/desktop_settings.rs::set_require_password_for_secrets set_require_password_for_secrets_at( inside crate::commands::off_window_thread(app, move |app|',
    'src/adapters/platform/desktop_settings.rs::set_require_password_for_secrets_at return Ok(())',
    'src/adapters/platform/desktop_settings.rs::set_require_password_for_secrets_at verify_password_and_commit_in( top',
    'src/adapters/platform/desktop_settings.rs::set_website_icons_enabled set_website_icons_enabled_at( top',
    'src/adapters/platform/desktop_settings.rs::set_website_icons_enabled_at require_release_presence( inside if enabled',
    'src/adapters/platform/native_confirm.rs::connect condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/native_confirm.rs::gtk_dialog::open condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/native_confirm.rs::tests::open condition #[cfg(all(test, target_os = "linux"))]',
    'src/adapters/platform/native_confirm.rs::wide condition #[cfg(windows)]',
    'src/adapters/platform/session_guard.rs::connect condition #[cfg(target_os = "linux")]',
    'src/adapters/platform/system_path.rs::drop condition #[cfg(windows)]',
    'src/adapters/platform/system_path.rs::wide condition #[cfg(windows)]',
    'src/adapters/platform/terminal_origin.rs::drop condition #[cfg(any(target_os = "linux", windows))]',
    'src/adapters/platform/terminal_origin.rs::drop condition #[cfg(windows)]',
    'src/adapters/platform/update_install.rs::HeldInstaller::drop condition #![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]',
    'src/adapters/platform/update_install.rs::HeldInstaller::drop condition #[cfg(any(windows, test))]',
    'src/adapters/platform/update_install.rs::HeldInstaller::drop condition #[cfg(windows)]',
    'src/adapters/platform/update_install.rs::Root::drop condition #![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]',
    'src/adapters/platform/update_install.rs::Root::drop condition #[cfg(all(test, windows))]',
    'src/adapters/platform/update_install.rs::Root::drop condition #[cfg(any(windows, test))]',
    'src/adapters/platform/update_install.rs::StagedInstaller::drop condition #![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]',
    'src/adapters/platform/update_install.rs::StagedInstaller::drop condition #[cfg(any(windows, test))]',
    'src/adapters/platform/update_install.rs::StagedInstaller::drop condition #[cfg(windows)]',
    'src/adapters/platform/update_install.rs::StartedInstaller::drop condition #![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]',
    'src/adapters/platform/update_install.rs::StartedInstaller::drop condition #[cfg(any(windows, test))]',
    'src/adapters/platform/update_install.rs::StartedInstaller::drop condition #[cfg(windows)]',
    'src/adapters/platform/update_install.rs::new condition #![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]',
    'src/adapters/platform/update_install.rs::new condition #[cfg(all(test, windows))]',
    'src/adapters/platform/update_install.rs::new condition #[cfg(any(windows, test))]',
    'src/adapters/platform/update_install.rs::wide condition #![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]',
    'src/adapters/platform/update_install.rs::wide condition #[cfg(any(windows, test))]',
    'src/adapters/platform/update_install.rs::wide condition #[cfg(windows)]',
    'src/commands/backups.rs::delete_local_vault delete_local_vault_in_state( inside off_window_thread(app, move |app|',
    'src/commands/backups.rs::export_backup export_backup_in_state( bound result }',
    'src/commands/backups.rs::export_backup export_backup_in_state( result let result',
    'src/commands/backups.rs::export_backup export_backup_in_state( top',
    'src/commands/backups.rs::export_recovery_kit export_recovery_kit_in_state( bound result }',
    'src/commands/backups.rs::export_recovery_kit export_recovery_kit_in_state( result let result',
    'src/commands/backups.rs::export_recovery_kit export_recovery_kit_in_state( top',
    'src/commands/backups.rs::export_vault_csv export_vault_csv_in_state( bound result }',
    'src/commands/backups.rs::export_vault_csv export_vault_csv_in_state( result let result',
    'src/commands/backups.rs::export_vault_csv export_vault_csv_in_state( top',
    'src/commands/backups.rs::export_vault_json export_vault_json_in_state( bound result }',
    'src/commands/backups.rs::export_vault_json export_vault_json_in_state( result let result',
    'src/commands/backups.rs::export_vault_json export_vault_json_in_state( top',
    'src/commands/backups.rs::restore_backup restore_backup_in_state( inside off_window_thread(app, move |app|',
    'src/commands/breach_scan.rs::start_login_breach_scan start_breach_scan_in_state( top',
    'src/commands/documents.rs::remove_document_attachment remove_document_attachment_in_state( top',
    'src/commands/imports.rs::commit_import commit_import_in_state( top',
    'src/commands/lifecycle.rs::change_master_password change_master_password_before_a_key_change_in_state( inside off_window_thread(app, move |app| | if let Some(shown_kit) = staged_kit',
    'src/commands/lifecycle.rs::change_master_password change_master_password_in_state( inside off_window_thread(app, move |app| | if let Some(shown_kit) = staged_kit',
    'src/commands/lifecycle.rs::complete_recovery_setup complete_recovery_setup_in_state( inside off_window_thread(app, move |app|',
    'src/commands/lifecycle.rs::disable_windows_hello disable_windows_hello_in_state( inside off_window_thread(app, move |app|',
    'src/commands/lifecycle.rs::enable_windows_hello enable_windows_hello_in_state( inside off_window_thread(app, move |app|',
    'src/commands/lifecycle.rs::remove_unlock_pin remove_unlock_pin_in_state( inside off_window_thread(app, move |app|',
    'src/commands/lifecycle.rs::set_unlock_pin set_unlock_pin_in_state( inside off_window_thread(app, move |app|',
    'src/commands/lifecycle.rs::unlock_vault unlock_vault_in_state( inside off_window_thread(app, move |app|',
    'src/commands/logins.rs::merge_duplicate_logins merge_duplicate_logins_in_state( top',
    'src/commands/logins.rs::reveal_login_secret reveal_login_secret_in_state( result .map',
    'src/commands/logins.rs::reveal_login_secret reveal_login_secret_in_state( top',
    'src/commands/logins.rs::save_login save_login_in_state( top',
    'src/commands/quick_access.rs::copy_quick_access_field copy_quick_access_field_in_state( result .map',
    'src/commands/quick_access.rs::copy_quick_access_field copy_quick_access_field_in_state( top',
    'src/commands/recovery_replacement.rs::complete_recovery_replacement begin_recovery_replacement_completion_in_state( top',
    'src/commands/recovery_replacement.rs::complete_recovery_replacement complete_recovery_replacement_in_state( top',
    'src/commands/recovery_replacement.rs::request_recovery_replacement begin_recovery_replacement_request_in_state( top',
    'src/commands/release.rs::check_release_presence check_secret_read_presence( top',
    'src/commands/release.rs::grant_presence grant_with_password_in( top',
    'src/commands/release_record.rs::clear_release_record clear_release_record_in_state( top',
    'src/commands/release_record.rs::set_release_record_retention set_release_record_retention_in_state( top',
    'src/commands/secret_release.rs::check_login_breach item_field_in_state( top',
    'src/commands/secret_release.rs::copy_item_field copy_item_field_in_state( bound copied }',
    'src/commands/secret_release.rs::copy_item_field copy_item_field_in_state( result let copied',
    'src/commands/secret_release.rs::copy_item_field copy_item_field_in_state( top',
    'src/commands/secret_release.rs::release_item_field reveal_item_field_in_state( result .map',
    'src/commands/secret_release.rs::release_item_field reveal_item_field_in_state( top',
    'src/commands/secure_notes.rs::set_secure_note_lock set_secure_note_lock_in_state( top',
    'src/commands/sync.rs::sync_disable forget_sync_in_state( inside if crate::application::sync::disable_needs_leave(local.is_some(), force.unwrap_or(false)) | else',
    'src/commands/sync.rs::sync_disable leave_vault( inside if crate::application::sync::disable_needs_leave(local.is_some(), force.unwrap_or(false)) | else',
    'src/commands/sync.rs::sync_reset_vault reset_vault_in_state( top',
    'src/commands/sync_pairing.rs::sync_join_with_code join_preflight_in_state( top',
    'src/commands/sync_pairing.rs::sync_join_with_code join_with_code_in_state( top',
    'src/commands/sync_pairing.rs::sync_pairing_code pairing_code_in_state( top',
    'src/commands/sync_transfer.rs::leave_vault leave_vault_in_state( top',
    'src/commands/sync_transfer.rs::sync_check_fork_again clear_fork_alarm_in_state( top',
    'src/commands/sync_transfer.rs::sync_prepare_key_change prepare_key_change_in_state( top',
    'src/commands/sync_transfer.rs::sync_remove_device rekey_without_in_state( top',
    'src/commands/sync_transfer.rs::sync_resolve_conflict resolve_conflict_in_state( result ;',
    'src/commands/sync_transfer.rs::sync_resolve_conflict resolve_conflict_in_state( top',
    'src/commands/sync_transfer.rs::sync_rotate_vault_key rekey_without_in_state( top',
    'src/commands/sync_transfer.rs::sync_take_new_key take_new_key_in_state( top',
    'src/commands/sync_transfer_recovery.rs::sync_restore_conflict_backup restore_conflict_backup_in_state( top',
    'src/commands/terminal.rs::resolve_terminal_request presence.require( inside off_window_thread(app, move |app|',
    'src/commands/terminal.rs::resolve_terminal_request presence.require( result .is_ok',
    'src/commands/trash.rs::delete_trashed_item delete_trashed_item_in_state( top',
    'src/commands/trash.rs::empty_trash empty_trash_in_state( top',
    'src/terminal.rs::status condition cfg!(any(target_os = "linux", windows))',
    'src/terminal.rs::stopped condition #[cfg(any(target_os = "linux", windows))]',
    'unwrap_key_with_password defined sesame-core/src/api.rs::unwrap_key_with_password',
    'verify_master_password defined sesame-app/src/application/sync.rs::verify_master_password',
    'verify_master_password defined sesame-app/src/release.rs::verify_master_password',
    'verify_master_password_now_in_state defined sesame-app/src/application/sync_pairing.rs::verify_master_password_now_in_state',
    'verify_password_and_commit_in defined sesame-app/src/release.rs::verify_password_and_commit_in',
  ], 'a check or a function that reaches one now runs on fewer paths, sits under a compile condition or a macro, has another definition, has its result used differently, or has something return before it, so check that SECURITY.md still holds for every path')
  assert.deepEqual(testFilesWithoutDeclaration(), [], 'a file the scan skips as a test file is not declared under #[cfg(test)], so production code may be hidden from the scan')
  assert.deepEqual(hiddenCode(), ['src/commands/sync_transfer.rs include!("sync_transfer_recovery.rs");'], 'production code sits in a folder the scan skips, or is pulled in by #[path] or include!, so the scan may not see it')
  const checkNames = ['require_release_presence', 'require_secret_read_presence', 'require_secret_read_presence_in_session', 'check_secret_read_presence', 'require_everyday_release', 'check_everyday_release', 'grant_with_proof', 'grant_with_password', 'grant_with_password_in', 'grant_until', 'grant_after_unlock', 'generate_recovery_kit', 'prepare_recovery', 'adopt_with', 'master_password_proof', 'require_master_password_in_state', 'verify_master_password', 'verify_master_password_now_in_state', 'prove_master_password', 'prove_rotation_credentials', 'prove_pin_revocation', 'unwrap_key_with_password', 'ReleasePresence', 'SecretProof', 'NewRecoveryKit', 'NewKeyWraps', 'AdoptionWraps']
  assert.deepEqual([...renamedImports(checkNames)], [], 'a check, grant or kit maker is imported under another name, so the scan cannot see its callers')
  assert.deepEqual([...importsAs([...checkNames, 'Ok', 'Err'])], [], 'something is imported under the name of a check, grant or kit maker, or of Ok or Err, so a call by that name may not be what it looks like')
  assert.deepEqual([...referencesWithoutCall([...gateNeedles, 'grant_with_proof(', 'grant_with_password(', 'grant_with_password_in(', 'grant_until(', 'grant_after_unlock(', 'require_everyday_release_at(', 'check_everyday_release_at('].map((needle) => needle.replace(/^.*[.:]|\($/g, '')))], [], 'a check is passed around as a value, so the scan cannot see who calls it')
  const always = grant.slice(grant.indexOf('These actions need the check whether or not the setting is on:'))
  assert.ok(always.startsWith('These actions need the check'), 'the always-ask list is missing its lead line')
  for (const phrase of new Set(Object.values(listed))) assert.ok(always.includes(phrase), `the always-ask list does not name: ${phrase}`)

  const body = (file, name) => {
    const text = read(...file)
    const match = text.match(new RegExp(`fn ${name}\\([\\s\\S]*?\\n\\}`))
    assert.ok(match, `${name} is gone`)
    return match[0]
  }
  const app = ['src-tauri', 'sesame-app', 'src', 'application']
  assert.match(body([...app, 'record_writes.rs'], 'set_secure_note_lock_in_state'), /if !locked \{\s*require_release_presence\(state, presence\)\?;\s*\}/, 'the check on a note lock no longer applies only to removing it')
  assert.match(body([...app, 'release_record.rs'], 'set_release_record_retention_in_state'), /let shorter = days < vault\.release_record\.retention_days\(\);\s*if shorter \{\s*require_release_presence\(vault, presence\)\?;/, 'the Activity list check no longer applies only to shortening it')
  assert.match(body(['src-tauri', 'src', 'adapters', 'platform', 'desktop_settings.rs'], 'set_website_icons_enabled_at'), /if enabled \{\s*crate::commands::require_release_presence\(state, presence\)\?;/, 'the website icons check no longer applies only to turning them on')
  assert.match(read(...app, 'backups.rs'), /if current\.is_some\(\) \{\s*require_release_presence\(state, presence\)\?;\s*\}/, 'the restore check no longer applies only over an open vault')
})

test('the security policy names every action that asks for the master password each time', () => {
  const each = policyBullet('Some actions ask you to type the master password each time')
  const sync = 'the Sync actions that add a device, join, reset, leave or forget a vault, change or take the vault key, remove a device or clear a fork warning'
  const listed = {
    'sesame-app/src/application/backups.rs::delete_local_vault_in_state': 'deleting the vault from this device',
    'sesame-app/src/application/unlock.rs::change_master_password_with': 'Changing the master password asks each time for the recovery kit instead, and Settings cannot save the change without one. For a vault with no kit, Sesame\'s native code takes the current master password, which Settings does not offer',
    'sesame-app/src/application/unlock.rs::set_unlock_pin_in_state': 'turning PIN unlock or Windows Hello on or off',
    'sesame-app/src/application/unlock.rs::remove_unlock_pin_in_state': 'turning PIN unlock or Windows Hello on or off',
    'sesame-app/src/application/unlock.rs::enable_windows_hello_in_state': 'turning PIN unlock or Windows Hello on or off',
    'sesame-app/src/application/unlock.rs::disable_windows_hello_in_state': 'turning PIN unlock or Windows Hello on or off',
    'sesame-app/src/application/recovery_replacement.rs::complete_recovery_replacement_in_state': 'getting a new recovery kit after the wait',
    'src/adapters/platform/desktop_settings.rs::set_require_password_for_secrets_at': 'turning off the setting above',
    'src/adapters/network/account_api.rs::link_desktop_service': 'linking or disconnecting a Sesame account or your own server',
    'src/adapters/network/account_api.rs::link_custom_server': 'linking or disconnecting a Sesame account or your own server',
    'src/adapters/network/account_api.rs::disconnect_service': 'linking or disconnecting a Sesame account or your own server',
    'sesame-app/src/application/sync_pairing.rs::pairing_code_in_state': sync,
    'sesame-app/src/application/sync_join.rs::join_preflight_in_state': sync,
    'sesame-app/src/application/sync_adopt.rs::finish_adoption_in_state': sync,
    'sesame-app/src/application/sync.rs::reset_vault_in_state': sync,
    'sesame-app/src/application/sync.rs::forget_sync_in_state': sync,
    'sesame-app/src/application/sync.rs::prepare_key_change_in_state': sync,
    'sesame-app/src/application/sync_transfer.rs::adopt_journal_key_in_state': sync,
    'sesame-app/src/application/sync_transfer.rs::take_new_key_checked': sync,
    'sesame-app/src/application/sync_transfer.rs::rekey_without_in_state': sync,
    'sesame-app/src/application/sync.rs::clear_fork_alarm_in_state': sync,
  }
  const helpers = [
    'sesame-core/src/storage.rs::prove_pin_revocation',
    'sesame-core/src/storage.rs::prove_rotation_credentials',
    'sesame-core/src/storage.rs::replace_recovery_kit_for_session',
    'sesame-core/src/storage.rs::rotate_master_password_for_session',
    'sesame-app/src/application/sync.rs::master_password_proof',
    'sesame-app/src/application/sync.rs::require_master_password_in_state',
    'sesame-app/src/application/sync.rs::verify_master_password',
    'sesame-app/src/application/sync_pairing.rs::verify_master_password_now_in_state',
    'sesame-app/src/application/unlock.rs::prove_master_password',
    'sesame-app/src/application/lifecycle.rs::unlock_vault_in_state',
    'sesame-app/src/release.rs::grant_with_password',
    'src/commands/lifecycle.rs::unlock_vault',
  ]
  const asking = [...functionsCalling(['master_password_proof(', 'require_master_password_in_state(', 'verify_master_password_now_in_state(', 'prove_master_password(', 'prove_rotation_credentials(', 'prove_pin_revocation(', 'verify_password_and_commit_in(', 'SecretProof::master_password(', 'replace_recovery_kit_for_session(', 'rotate_master_password_for_session(', 'unwrap_key_with_password(', 'verify_master_password(', 'unlock_vault_in_state('])]
    .filter((caller) => !helpers.includes(caller))
    .sort()
  assert.deepEqual(asking, Object.keys(listed).sort(), 'an action gained or lost a typed master password, so the list in SECURITY.md needs the same change')
  for (const phrase of new Set(Object.values(listed))) assert.ok(each.includes(phrase), `the each-time line does not name: ${phrase}`)
  assert.ok(each.includes('whatever the setting and any check before them'))
  const rotation = read('src-tauri', 'sesame-core', 'src', 'storage.rs').match(/pub fn prove_rotation_credentials\([\s\S]*?\n\}/)
  assert.ok(rotation, 'prove_rotation_credentials is gone, so the master password change line needs a new source')
  assert.match(rotation[0], /if settings\.has_recovery\(\) \{\s*let recovery_kit =\s*recovery_kit\.ok_or\("Enter your recovery kit to change the master password\."\)\?;\s*let current = current_password\s*\.map\(\|password\| SecretProof::master_password\(settings, password\)\)\s*\.transpose\(\)\?;/, 'a master password change with a kit now asks for the current password too, or no longer asks for the kit')
  const revocation = read('src-tauri', 'sesame-core', 'src', 'storage.rs').match(/pub fn prove_pin_revocation\([\s\S]*?\n\}/)
  assert.ok(revocation, 'prove_pin_revocation is gone, so the PIN removal line needs a new source')
  assert.match(revocation[0], /master_password: SecretProof::master_password\(settings, master_password\)\?,\s*recovery_kit: SecretProof::recovery_kit\(settings, recovery_kit\)\?,/, 'removing the PIN no longer asks for both the master password and the recovery kit')
  assert.ok(each.includes('Removing the PIN asks for the recovery kit as well as the master password'))
  assert.match(rotation[0], /\} else \{\s*let current_password =\s*current_password\.ok_or\("Enter your current master password to change it\."\)\?;/, 'a master password change without a kit no longer asks for the current password')
})

const releaseWorkflows = ['release-early-access.yml', 'release-linux-early-access.yml']
const privateSigningSecret = /secrets\.(?:SESAME_RELEASE_CANDIDATE_SIGNING_KEY|TAURI_SIGNING_PRIVATE_KEY|TAURI_SIGNING_PRIVATE_KEY_PASSWORD)\s*\}\}/
const jobNames = (body) => [...body.matchAll(/^ {2}([a-z0-9_-]+):$/gm)].map(([, name]) => name)

test('release jobs restore no cache that another run could have written', () => {
  for (const workflow of releaseWorkflows) {
    const body = read('.github', 'workflows', workflow)
    assert.doesNotMatch(body, /uses:\s*Swatinem\/rust-cache@/, `${workflow} restores a Rust cache written by another run`)
    assert.doesNotMatch(body, /^\s+cache:/m, `${workflow} restores a package cache written by another run`)
  }
})

test('release workflows read public keys from variables and open release-build only to sign', () => {
  for (const workflow of releaseWorkflows) {
    const body = read('.github', 'workflows', workflow)
    assert.doesNotMatch(body, /secrets\.[A-Z_]*PUBLIC_KEY/, `${workflow} reads a public key from a secret, which puts the job in a secret environment for no reason`)
    for (const name of jobNames(body)) {
      const job = jobBlock(body, name)
      const signs = privateSigningSecret.test(job)
      const opensSigning = /^\s+environment:\s*release-build\s*$/m.test(job)
      const problem = signs ? 'reads a signing key outside release-build' : 'opens release-build without signing anything'
      assert.equal(opensSigning, signs, `${workflow} ${name} ${problem}`)
      if (/^\s+environment:\s*release-publish\s*$/m.test(job)) {
        assert.doesNotMatch(job, privateSigningSecret, `${workflow} ${name} publishes and must not read a signing key`)
      }
    }
  }
})

test('private signing jobs cannot compile application code or stage sidecars', () => {
  for (const workflow of workflows) {
    const body = read(workflow)
    for (const [, name] of body.matchAll(/^ {2}([a-z0-9_-]+):$/gm)) {
      const job = jobBlock(body, name)
      if (!/secrets\.(?:SESAME_RELEASE_CANDIDATE_SIGNING_KEY|TAURI_SIGNING_PRIVATE_KEY)\s*\}\}/.test(job)) continue
      for (const script of runScriptBlocks(job)) {
        assert.doesNotMatch(script, /cargo\s+(?:build|test|run|install)|desktop:host:stage|tauri\s+build|desktop:ci|release:check/, `${workflow} ${name} compiles code beside a signing key`)
      }
    }
  }
})
