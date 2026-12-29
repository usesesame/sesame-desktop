import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import test from 'node:test'

import {
  auditRetryDelaysMs,
  cargoFindings,
  cargoLockFindings,
  evaluateFindings,
  loadExceptions,
  npmFindings,
  registryUnavailable,
  reportFrom,
  retryTransient,
  validateExceptions,
} from './audit-dependencies.mjs'

const root = path.resolve(import.meta.dirname, '..')
const today = '2026-10-24'

const exception = (overrides = {}) => ({
  id: 'GHSA-xq3m-2v4x-88gg',
  package: 'example-parser',
  reason: 'The parser only reads files the build writes itself.',
  reviewed: '2026-10-20',
  expires: '2026-11-19',
  ...overrides,
})

const npmReport = (via) => ({ auditReportVersion: 2, vulnerabilities: { 'example-parser': { name: 'example-parser', via } } })

const advisory = (overrides = {}) => ({
  source: 1100001,
  name: 'example-parser',
  title: 'Example parser reads past its buffer',
  url: 'https://github.com/advisories/GHSA-xq3m-2v4x-88gg',
  severity: 'high',
  ...overrides,
})

test('the committed exceptions file is valid today', () => {
  assert.doesNotThrow(() => loadExceptions(new Date().toISOString().slice(0, 10)))
})

test('the supply chain job audits npm and Rust through the exceptions gate', () => {
  const workflow = readFileSync(path.join(root, '.github', 'workflows', 'ci.yml'), 'utf8')
  assert.match(workflow, /run: node tools\/audit-dependencies\.mjs$/m)
  assert.doesNotMatch(workflow, /run: npm audit\b/, 'a bare npm audit ignores the reviewed exceptions')
  assert.doesNotMatch(workflow, /run: cargo audit\b/, 'a bare cargo audit ignores the reviewed exceptions')
})

test('an exception must be well formed', () => {
  assert.throws(() => validateExceptions({}, today), /"entries" array/)
  assert.throws(() => validateExceptions({ entries: [exception({ id: 'CVE-2026-1' })] }, today), /GHSA or RUSTSEC/)
  assert.throws(() => validateExceptions({ entries: [exception({ reason: ' ' })] }, today), /needs a reason/)
  assert.throws(() => validateExceptions({ entries: [exception({ expires: '2026-02-30' })] }, today), /YYYY-MM-DD/)
  assert.throws(() => validateExceptions({ entries: [{ ...exception(), note: 'extra' }] }, today), /exactly an id/)
  assert.throws(() => validateExceptions({ entries: [exception(), exception()] }, today), /listed twice/)
})

test('an exception lasts at most 30 days from its review and fails once it expires', () => {
  assert.doesNotThrow(() => validateExceptions({ entries: [exception({ reviewed: '2026-10-24', expires: '2026-11-23' })] }, today))
  assert.throws(() => validateExceptions({ entries: [exception({ reviewed: '2026-10-24', expires: '2026-11-24' })] }, today), /within 30 days/)
  assert.throws(() => validateExceptions({ entries: [exception({ reviewed: '2026-10-25', expires: '2026-11-01' })] }, today), /after today/)
  assert.throws(() => validateExceptions({ entries: [exception({ reviewed: '2026-09-30', expires: '2026-10-23' })] }, today), /expired on 2026-10-23/)
  assert.doesNotThrow(() => validateExceptions({ entries: [exception({ reviewed: '2026-09-30', expires: '2026-10-24' })] }, today))
})

test('npm advisories at high and critical fail and lower ones do not', () => {
  const findings = npmFindings(npmReport([advisory(), advisory({ severity: 'moderate', url: 'https://github.com/advisories/GHSA-2222-3333-4444' }), 'example-parent']))
  assert.deepEqual(findings.map(({ id, severity }) => [id, severity]), [['GHSA-xq3m-2v4x-88gg', 'high']])
  assert.equal(npmFindings(npmReport([advisory({ severity: 'critical' })]))[0].severity, 'critical')
})

test('a failed or empty audit fails closed', () => {
  assert.throws(() => npmFindings({ error: { code: 'ENOAUDIT', summary: 'the registry is unreachable' } }), /the registry is unreachable/)
  assert.throws(() => npmFindings({}), /did not return a report/)
  assert.throws(() => cargoFindings({}), /did not return a report/)
})

test('an exception accepts only the advisory and package it names', () => {
  const findings = [
    ...npmFindings(npmReport([advisory()])),
    ...cargoFindings({ vulnerabilities: { list: [{ advisory: { id: 'RUSTSEC-2026-0001', title: 'Example crate' }, package: { name: 'example-crate' } }] } }),
  ]
  const result = evaluateFindings(findings, [
    exception(),
    exception({ id: 'RUSTSEC-2026-0001', package: 'another-crate' }),
  ])
  assert.deepEqual(result.accepted.map(({ id }) => id), ['GHSA-xq3m-2v4x-88gg'])
  assert.deepEqual(result.blocking.map(({ id, package: name }) => [id, name]), [['RUSTSEC-2026-0001', 'example-crate']])
  assert.deepEqual(result.unused.map(({ package: name }) => name), ['another-crate'])
})

test('an npm advisory without a GHSA identifier can never be accepted', () => {
  const findings = npmFindings(npmReport([advisory({ url: 'https://example.invalid/advisory' })]))
  assert.equal(findings[0].id, 'npm advisory 1100001')
  assert.equal(evaluateFindings(findings, [exception()]).blocking.length, 1)
})

test('an unreachable registry is told apart from a failed request and from a real report', () => {
  assert.equal(registryUnavailable({ message: 'Service Unavailable', statusCode: 503 }), true)
  assert.equal(registryUnavailable({ message: 'Bad Gateway', statusCode: 502 }), true)
  assert.equal(registryUnavailable({ error: { code: 'E504', summary: 'Gateway Timeout' } }), true)
  assert.equal(registryUnavailable({ error: { code: 'ECONNRESET', summary: 'socket hang up' } }), true)
  assert.equal(registryUnavailable({ message: 'request to https://registry.example.test failed, reason: getaddrinfo ENOTFOUND' }), true)
  assert.equal(registryUnavailable({ message: 'Forbidden', statusCode: 403 }), false)
  assert.equal(registryUnavailable({ message: 'Too Many Requests', statusCode: 429 }), false)
  assert.equal(registryUnavailable({ error: { code: 'ENOAUDIT', summary: 'the registry has no audit endpoint' } }), false)
  assert.equal(registryUnavailable({ error: { code: 'E404', summary: 'not found' } }), false)
  assert.equal(registryUnavailable(npmReport([advisory()])), false)
  assert.equal(registryUnavailable({ auditReportVersion: 2, vulnerabilities: {} }), false)
  assert.equal(registryUnavailable(null), false)
})

test('a failed audit step is retried with a growing wait and then gives up', async () => {
  const unavailable = () => Object.assign(new Error('registry unavailable'), { transient: true })
  const waits = []
  let calls = 0
  const report = await retryTransient(
    async () => {
      calls += 1
      if (calls < 4) throw unavailable()
      return { vulnerabilities: {} }
    },
    { wait: async (ms) => waits.push(ms) },
  )
  assert.deepEqual(report, { vulnerabilities: {} })
  assert.equal(calls, 4)
  assert.deepEqual(waits, auditRetryDelaysMs)

  calls = 0
  await assert.rejects(
    retryTransient(async () => {
      calls += 1
      throw unavailable()
    }, { wait: async () => {} }),
    /registry unavailable/,
  )
  assert.equal(calls, auditRetryDelaysMs.length + 1)
})

test('a failure that is not transient is never retried', async () => {
  let calls = 0
  await assert.rejects(
    retryTransient(async () => {
      calls += 1
      throw new Error('npm audit did not return a report')
    }, { wait: async () => assert.fail('waited before a retry') }),
    /did not return a report/,
  )
  assert.equal(calls, 1)
})

test('a tool that prints a report and fails is read, and one that prints nothing is transient', async () => {
  const findings = await reportFrom(process.execPath, ['-e', "console.log(JSON.stringify({ vulnerabilities: { list: [] } })); process.exit(1)"], root)
  assert.deepEqual(findings, { vulnerabilities: { list: [] } })
  await assert.rejects(
    reportFrom(process.execPath, ['-e', "console.error('could not fetch the advisory database'); process.exit(2)"], root),
    (error) => error.transient === true && /could not fetch the advisory database/.test(error.message),
  )
  await assert.rejects(reportFrom(process.execPath, ['-e', 'console.log("not json")'], root), (error) => error instanceof SyntaxError && !error.transient)
  await assert.rejects(reportFrom('fictional-audit-tool-that-does-not-exist', [], root), (error) => error.code === 'ENOENT' && !error.transient)
})

const availabilityVector = 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H'
const globReport = (cwe, name = 'example-glob', cvss = { score: 7.5, vectorString: availabilityVector }) =>
  npmReport([
    advisory({
      name,
      url: 'https://github.com/advisories/GHSA-fc5q-39xc-vjpf',
      ...(cwe === undefined ? {} : { cwe }),
      ...(cvss === null ? {} : { cvss }),
    }),
  ])
test('resource exhaustion in an npm package is a notice, because npm packages only build the app', () => {
  for (const cwe of [['CWE-1333'], ['CWE-400', 'CWE-405'], ['CWE-407'], ['CWE-770'], ['CWE-834']]) {
    const result = evaluateFindings(npmFindings(globReport(cwe)), [])
    assert.deepEqual(result.blocking, [], cwe.join())
    assert.deepEqual(result.buildTools.map(({ package: name, cwe: weaknesses }) => [name, weaknesses]), [['example-glob', cwe]])
  }
})

test('a build tool advisory with another or no weakness still fails', () => {
  for (const cwe of [undefined, [], ['CWE-94'], ['CWE-22'], ['CWE-1321'], ['CWE-506'], ['CWE-1333', 'CWE-78'], 'CWE-1333']) {
    const result = evaluateFindings(npmFindings(globReport(cwe)), [])
    assert.equal(result.blocking.length, 1, JSON.stringify(cwe))
    assert.deepEqual(result.buildTools, [], JSON.stringify(cwe))
  }
})

test('resource exhaustion in a crate still fails', () => {
  const cargo = cargoFindings({ vulnerabilities: { list: [{ advisory: { id: 'RUSTSEC-2026-0001' }, package: { name: 'example-glob' } }] } })
  assert.equal(evaluateFindings(cargo.map((finding) => ({ ...finding, cwe: ['CWE-1333'], cvss: [availabilityVector] })), []).blocking.length, 1)
})

test('the app takes nothing from npm', () => {
  const { dependencies, optionalDependencies } = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'))
  assert.deepEqual([dependencies, optionalDependencies], [undefined, undefined])
})

test('resource exhaustion with confidentiality or integrity impact, or without a readable vector, still fails', () => {
  const cases = {
    'high confidentiality and integrity': { score: 9.1, vectorString: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:N' },
    'low integrity': { score: 8.2, vectorString: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:L/A:H' },
    'no vector': { score: 0, vectorString: null },
    'unparseable vector': { score: 7.5, vectorString: 'AV:N/AC:L/C:N/I:N/A:H' },
    'repeated metric': { score: 7.5, vectorString: 'CVSS:3.1/AV:N/C:N/I:N/I:H/A:H' },
    'missing integrity metric': { score: 7.5, vectorString: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/A:H' },
    'no cvss field': null,
  }
  for (const [label, cvss] of Object.entries(cases)) {
    const result = evaluateFindings(npmFindings(globReport(['CWE-400'], 'example-glob', cvss)), [])
    assert.equal(result.blocking.length, 1, label)
    assert.deepEqual(result.buildTools, [], label)
  }
  const v4 = { score: 8.7, vectorString: 'CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:N/VI:N/VA:H/SC:N/SI:N/SA:N' }
  assert.equal(evaluateFindings(npmFindings(globReport(['CWE-1333'], 'example-glob', v4)), []).buildTools.length, 1)
  const v4Subsequent = { score: 8.7, vectorString: 'CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:N/VI:N/VA:H/SC:N/SI:H/SA:N' }
  assert.equal(evaluateFindings(npmFindings(globReport(['CWE-1333'], 'example-glob', v4Subsequent)), []).blocking.length, 1)
})

test('a Rust advisory in either lockfile is reported once with the lockfiles it affects', async () => {
  const report = (...names) => ({
    vulnerabilities: { list: names.map((name) => ({ advisory: { id: 'RUSTSEC-2026-0001', title: 'Example' }, package: { name } })) },
  })
  const reports = {
    'src-tauri/Cargo.lock': report('shared-crate'),
    'src-lattice/Cargo.lock': report('shared-crate', 'native-crate'),
  }
  const read = []
  const findings = await cargoLockFindings(async (lockfile) => {
    read.push(lockfile)
    return reports[lockfile]
  })
  assert.deepEqual(read, Object.keys(reports))
  assert.deepEqual(findings.map(({ package: name, lockfiles }) => [name, lockfiles]), [
    ['shared-crate', ['src-tauri/Cargo.lock', 'src-lattice/Cargo.lock']],
    ['native-crate', ['src-lattice/Cargo.lock']],
  ])
  assert.equal(evaluateFindings(findings, []).blocking.length, 2)
})
