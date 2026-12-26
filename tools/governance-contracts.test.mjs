import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

import { dependencyGraphs } from './dependency-admission.mjs'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')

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
    const match = lines[index].match(/^(\s*(?:- )?)run:\s*(.*)$/)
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
  for (const name of ['build-and-test', 'test-packages']) {
    const job = jobBlock(body, name)
    assert.doesNotMatch(job, /^\s+environment:/m, `the Linux ${name} job must not run behind a protected environment`)
    assert.doesNotMatch(job, /id-token/, `the Linux ${name} job must not be able to mint an OIDC token`)
    assert.doesNotMatch(job, /secrets\./, `the Linux ${name} job must not read a secret`)
    assert.doesNotMatch(job, /SESAME_RELEASE_CANDIDATE_SIGNING_KEY/, `the candidate signing key must not be available to the Linux ${name} job`)
  }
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
  for (const control of ['/package-lock.json', '/src-tauri/Cargo.lock', '/src-lattice/Cargo.lock']) {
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
  for (const { cargoLockFile } of dependencyGraphs) {
    const directory = cargoLockFile.slice(0, cargoLockFile.lastIndexOf('/'))
    assert.ok(body.includes(`package-ecosystem: cargo\n    directory: /${directory}\n`), `dependabot does not update ${directory}`)
  }
  assert.match(jobBlock(read('.github', 'workflows', 'ci.yml'), 'supply-chain'), /supply-chain:sbom:native[\s\S]*sbom:audit -- --sbom "release-evidence\/sesame-native-/)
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

test('the Rust checks need no staged helper, and every package still builds and stages the real ones', async () => {
  const { UNSTAGED_TAURI_CONFIG } = await import('./browser-host.mjs')
  const { scripts } = JSON.parse(read('package.json'))
  const ci = read('.github', 'workflows', 'ci.yml')
  const cargo = 'node tools/cargo-unstaged.mjs'
  assert.equal(scripts['desktop:lint:rust'], `cargo fmt --manifest-path src-tauri/Cargo.toml --all --check && ${cargo} clippy --manifest-path src-tauri/Cargo.toml --all-targets --locked`)
  assert.equal(scripts['desktop:test:rust'], `${cargo} test --manifest-path src-tauri/Cargo.toml --locked`)
  assert.match(read('tools', 'cargo-unstaged.mjs'), /TAURI_CONFIG: UNSTAGED_TAURI_CONFIG/)
  assert.deepEqual(runScriptBlocks(jobBlock(ci, 'windows-rust-lint')), ['npm ci', 'npm run desktop:build', 'npm run desktop:lint:rust'])
  assert.deepEqual(runScriptBlocks(jobBlock(ci, 'windows-rust-test')), ['npm ci', 'npm run desktop:build', 'npm run desktop:test:rust'])
  const linux = jobBlock(ci, 'linux-rust')
  const config = linux.match(/^ {6}TAURI_CONFIG: '(.+)'$/m)
  assert.deepEqual(JSON.parse(config?.[1] ?? 'null'), JSON.parse(UNSTAGED_TAURI_CONFIG))
  assert.doesNotMatch(ci.replace(linux, ''), /TAURI_CONFIG:/)
  for (const name of ['windows-rust-lint', 'windows-rust-test', 'linux-rust']) {
    assert.doesNotMatch(jobBlock(ci, name), /continue-on-error:|desktop:host:stage|stage-browser-host|--release|--profile[= ]release/, name)
  }
  assert.match(jobBlock(ci, 'windows-installer'), /npx tauri build --bundles nsis/)
  for (const command of ['desktop:contracts', 'desktop:check']) {
    assert.ok(runScriptBlocks(jobBlock(ci, 'windows-installer')).includes(`npm run ${command}`), command)
  }
  const configFile = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  const windows = JSON.parse(read('src-tauri', 'tauri.windows.conf.json'))
  assert.equal(configFile.build.beforeBuildCommand, 'npm run desktop:bundle:prepare')
  assert.equal(windows.build?.beforeBuildCommand, undefined)
  assert.equal(scripts['desktop:bundle:prepare'], 'npm run desktop:build && npm run desktop:host:stage')
  assert.equal(scripts['desktop:host:stage'], 'node tools/stage-browser-host.mjs')
  assert.match(read('tools', 'stage-browser-host.mjs'), /buildBrowserHost\(\{[^}]*release: true/)
})

test('Linux runs every Rust check and the Sync service checks', () => {
  const ci = read('.github', 'workflows', 'ci.yml')
  const linux = jobBlock(ci, 'linux-rust')
  const commands = runScriptBlocks(linux).map(block => block.trim())
  const build = commands.indexOf('npm run desktop:build')
  assert.ok(build >= 0)
  assert.deepEqual(commands.slice(build + 1, build + 3), ['npm run desktop:lint:rust', 'npm run desktop:test:rust'])
  assert.doesNotMatch(linux, /^ {6,}(?:- )?if:/m)
  assert.match(linux, /^ +npm run types:generate$/m)
  assert.equal(linux.match(/ -- --ignored 2>&1 \| tee "\$RUNNER_TEMP\/sync-e2e/g)?.length, 4)
  assert.equal(linux.match(/grep -q 'test result: ok\. 1 passed' "\$RUNNER_TEMP\/sync-e2e/g)?.length, 4)
  assert.match(linux, /native_confirm -- --ignored --test-threads=1/)
  assert.match(linux, /node tools\/test-browser-host-pipe\.mjs/)
  assert.match(linux, /node tools\/run-sync-joins\.mjs/)
  assert.match(linux, /node tools\/run-real-sync-station\.mjs/)
})

test('only checks and unshipped packages change the build profile', () => {
  const ci = read('.github', 'workflows', 'ci.yml')
  const tests = ['windows-rust-lint', 'windows-rust-test', 'windows-native', 'linux-rust']
  const packages = ['windows-installer', 'windows-app-switch', 'linux-bundles', 'linux-installed', 'linux-app-switch', 'extension-station']
  for (const name of jobNames(ci)) {
    const settings = [...jobBlock(ci, name).matchAll(/^ +(CARGO_PROFILE_\w+): '(\w+)'$/gm)].map(([, key, value]) => `${key}=${value}`)
    if (tests.includes(name)) assert.deepEqual(settings, ['CARGO_PROFILE_DEV_DEBUG=0', 'CARGO_PROFILE_TEST_DEBUG=0'], name)
    else assert.deepEqual(settings, packages.includes(name) ? ['CARGO_PROFILE_RELEASE_LTO=off'] : [], name)
  }
  const others = workflows.filter(workflow => read(workflow) !== ci)
  assert.equal(others.length, workflows.length - 1)
  for (const workflow of others) assert.doesNotMatch(read(workflow), /CARGO_PROFILE_/, workflow)
  for (const folder of ['src-tauri', 'src-lattice']) {
    assert.match(read(folder, 'Cargo.toml'), /^\[profile\.release\]\nlto = true\nstrip = "symbols"\noverflow-checks = true$/m, folder)
  }
})

test('the cheaper key derivation is only ever a test dependency', () => {
  const feature = 'low-cost-test-kdf'
  const manifests = ['src-tauri', 'src-tauri/sesame-app', 'src-tauri/sesame-core', 'src-tauri/sesame-platform', 'src-tauri/sesame-sync', 'src-lattice', 'src-lattice/ui']
  for (const folder of manifests) {
    const sections = read(...folder.split('/'), 'Cargo.toml').split(/^(?=\[)/m)
    for (const section of sections) {
      const heading = section.split('\n', 1)[0]
      if (heading === '[features]') {
        assert.deepEqual(section.match(/^.*low-cost-test-kdf.*$/gm) ?? [], folder === 'src-tauri/sesame-core' ? [`${feature} = []`] : [], folder)
      } else if (heading !== '[dev-dependencies]') {
        assert.ok(!section.includes(feature), `${folder} ${heading} enables ${feature}`)
      }
    }
  }
  assert.match(read('src-tauri', 'sesame-core', 'src', 'test_kdf.rs'), /#\[cfg\(not\(debug_assertions\)\)\]\ncompile_error!\(/)
  for (const workflow of workflows) assert.ok(!read(workflow).includes(feature), workflow)
})
