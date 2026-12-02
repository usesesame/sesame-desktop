import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')

const NAME = /^[a-z0-9][a-z0-9_.:-]{0,47}$/
const SESSION = /^[A-Za-z0-9_-]{8,32}$/
const SERVER_MAX_EVENTS = 2000
const SERVER_MAX_UNTIED_EVENTS = 500
const SYNC_STATE = /^[a-z_]{1,32}$/
const HEX_RUN = /[0-9A-Fa-f]{32,}/
const SECRET_ASSIGNMENT = /((?:^|[^a-z])pin|password|passwd|pwd|passphrase|totp|otp|seed|secret|token|api[ _-]?key|backup[ _-]?code|recovery[ _-]?code|private[ _-]?key)\s*[:=：]/i
const PIN_NUMBER = /\bpin\b[ \t]*(?:[:=：]|(?:is|was)[ \t]+)?[ \t]*\d{4,8}\b/i
const LONG_TOKEN = /(?:^|[^A-Za-z0-9_-])(?:[A-Fa-f0-9]{40,}|[A-Za-z0-9_-]{48,})(?:$|[^A-Za-z0-9_-])/
const RECOVERY_KIT = /(?:^|[^A-Za-z0-9-])[ABCDEFGHJKLMNPQRSTUVWXYZ23456789]{5}(?:-\s*[ABCDEFGHJKLMNPQRSTUVWXYZ23456789]{5}){4}(?:$|[^A-Za-z0-9-])/i
const BASE32 = /(?:^|[^A-Za-z0-9])([A-Z2-7]{16,})(?:$|[^A-Za-z0-9])/g
const BASE64 = /(?:^|[^A-Za-z0-9+/=_-])([A-Za-z0-9+/_-]{31,}={0,2})(?:$|[^A-Za-z0-9+/=_-])/g
const LINK_CODE = /\bSESAME-[A-Z0-9]{4}(?:[ -]?[A-Z0-9]{4})+\b/
const SEED_PHRASE = /\b(?:seed|mnemonic|recovery)\s+(?:phrase|words?)\b[\s\S]{0,24}?(?:(?:[a-z]{3,8}[ \t]+){11,}[a-z]{3,8}|(?:[A-Z]{3,8}[ \t]+){11,}[A-Z]{3,8})/i
const SECRET_PROSE = /\b(?:master\s+)?(?:password|passphrase|recovery\s+kit|recovery\s+code|backup\s+code|totp|otp|2fa\s+code|seed|api\s+key|secret\s+key|private\s+key|access\s+token|session\s+token)s?\s+(?:is|was|are|were)\s+["']?([^\s"']{8,})/gi

function proseSecret(value) {
  const trimmed = value.replace(/^[.,;:!?)\]}"']+|[.,;:!?)\]}"']+$/g, '')
  if (trimmed.length < 8) return false
  const classes = [/[a-z]/, /[A-Z]/, /[0-9]/, /[!@#$%^&*()\-_=+[\]{}|\\/<>?~`]/].filter((pattern) => pattern.test(trimmed)).length
  return classes >= 2
}

function base64Shaped(value) {
  if (value.length < 32) return false
  if (value.length < 43 && !/[+=]/.test(value)) return false
  return /[0-9]/.test(value) && /[A-Z]/.test(value) && /[a-z]/.test(value)
}

function looksSecret(value) {
  const lower = value.toLowerCase()
  if (lower.includes('otpauth://') || lower.includes('-----begin')) return true
  if (SECRET_ASSIGNMENT.test(value) || PIN_NUMBER.test(value) || LONG_TOKEN.test(value) || SEED_PHRASE.test(value) || LINK_CODE.test(value) || RECOVERY_KIT.test(value)) return true
  if (HEX_RUN.test(value)) return true
  for (const match of value.matchAll(BASE32)) if (/[2-7]/.test(match[1])) return true
  for (const match of value.matchAll(BASE64)) {
    if (value[match.index] === '.' || match[1].startsWith('/')) continue
    if (base64Shaped(match[1])) return true
  }
  for (const match of value.matchAll(SECRET_PROSE)) if (proseSecret(match[1])) return true
  return false
}

function braceBody(text, start) {
  const open = text.indexOf('{', start)
  let depth = 0
  for (let i = open; i < text.length; i += 1) {
    if (text[i] === '{') depth += 1
    else if (text[i] === '}') {
      depth -= 1
      if (depth === 0) return text.slice(open + 1, i)
    }
  }
  return ''
}

function listed(source, name) {
  const start = source.indexOf(`fn ${name}(`)
  assert.ok(start >= 0, `${name} is missing from diagnostics.rs`)
  return [...braceBody(source, start).matchAll(/"([^"]*)"/g)].map((match) => match[1])
}

function commandBody(source, name) {
  const start = source.search(new RegExp(`pub (?:async )?fn ${name}\\(`))
  assert.ok(start >= 0, `${name} is missing`)
  const next = source.indexOf('\n#[tauri::command]', start)
  return source.slice(start, next === -1 ? source.length : next)
}

test('every name the desktop can log passes the rules the support server applies', () => {
  const diagnostics = read('src-tauri', 'src', 'diagnostics.rs')
  const names = new Set(['terminal'])
  for (const list of ['allowed_operation', 'allowed_code', 'allowed_browser_host_code', 'allowed_terminal_code', 'severity']) {
    for (const name of listed(diagnostics, list)) names.add(name)
  }
  const refused = [...names].filter((name) => !NAME.test(name) || looksSecret(name))
  assert.deepEqual(refused, [], `the support server would refuse a report holding:\n  ${refused.join('\n  ')}`)
  for (const label of ['session-0001', 'session-2000']) {
    assert.ok(SESSION.test(label) && !looksSecret(label), `${label} would be refused`)
  }
  for (const state of ['approved', 'pairing', 'not_enrolled']) {
    assert.ok(SYNC_STATE.test(state) && !looksSecret(state), `${state} would be refused`)
  }
})

test('the ported server rules refuse the canary shapes the report builder must keep out', () => {
  for (const value of ['K7Q2M-X9P4T-H3R5W-J8L2N-F6V8C', 'JBSWY3DPEHPK3PXP', 'token:x', '0123456789abcdef0123456789abcdef', 'SESAME-ABCD-EFGH']) {
    assert.ok(looksSecret(value), value)
  }
})

test('the report is built in Rust, from checked events, and the raw log is never copied out', () => {
  const diagnostics = read('src-tauri', 'src', 'diagnostics.rs')
  const report = read('src-tauri', 'src', 'diagnostics', 'report.rs')
  const exportBody = braceBody(diagnostics, diagnostics.indexOf('pub fn export('))
  assert.doesNotMatch(exportBody, /fs::copy/, 'export copies the raw log again')
  assert.match(exportBody, /build_report_from\(/)
  assert.match(report, /deny_unknown_fields/)
  assert.match(report, /fn reportable\(operation: &str, code: &str\) -> bool/)
  assert.match(report, /session_label\(/)
  assert.match(report, /crash_site: site_label\(event\.crash_site\)/)
  assert.match(report, /timestamp: event\.timestamp - event\.timestamp % 60/)
  assert.doesNotMatch(report, /String::from_utf8_lossy|to_string_lossy/)
})

test('the send command takes no destination or content and only the main window reaches it', () => {
  const support = read('src-tauri', 'src', 'commands', 'support.rs')
  const send = commandBody(support, 'send_diagnostics_report')
  const signature = send.slice(send.indexOf('(') + 1, send.indexOf(') -> '))
  const parameters = signature.replace(/<[^<>]*>/g, '').split(',').map((part) => part.trim()).filter(Boolean).map((part) => part.split(':')[0].trim())
  assert.deepEqual(parameters, ['app', 'window', 'held', 'report_id'])
  assert.match(send, /require_main_window\(&window\)\?/)
  assert.match(send, /send_in\(\s*&report_sources\(&app\)\?,\s*&held,\s*&report_id,\s*read_service_token,?\s*\)/)
  const sources = braceBody(support, support.indexOf('fn report_sources('))
  assert.match(sources, /official_base_url: service_api_base_url\(\)\.ok\(\)/)
  const core = braceBody(support, support.indexOf('pub(crate) async fn send_in('))
  assert.match(core, /held\.held_for\(report_id\)\?/)
  assert.match(core, /sources\.official_base_url\.as_deref\(\)/)
  assert.match(core, /report\.text\.as_bytes\(\)/)
  assert.doesNotMatch(core, /\.api_base_url|service_target|ServiceTarget|custom_server/)
  assert.match(commandBody(support, 'save_diagnostics_report'), /held\.held_for\(&report_id\)\?/)
  for (const name of ['prepare_diagnostics_report', 'save_diagnostics_report', 'close_diagnostics_report', 'clear_diagnostics', 'export_diagnostics']) {
    assert.match(commandBody(support, name), /require_main_window\(&window\)\?/, `${name} does not check the window`)
  }
  assert.match(support, /if window\.label\(\) != "main"/)

  const adapter = read('src-tauri', 'src', 'adapters', 'network', 'support_report.rs')
  assert.match(adapter, /client_with_timeouts\(&destination\.base_url, Some\(connect\), total\)/)
  assert.match(adapter, /REPORT_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs\(6\)/)
  assert.match(adapter, /DIAGNOSTICS_PATH: &str = "\/v1\/support\/diagnostics"/)
  assert.doesNotMatch(adapter, /Origin|User-Agent|\.json\(/)
  const service = read('src-tauri', 'sesame-app', 'src', 'network', 'account_service.rs')
  assert.match(braceBody(service, service.indexOf('pub fn client_with_timeouts(')), /\.redirect\(Policy::none\(\)\)/)
  assert.match(braceBody(service, service.indexOf('pub fn client_for_base(')), /client_with_timeouts\(base_url, None, Duration::from_secs\(12\)\)/)

  const manifests = JSON.parse(read('src-tauri', 'gen', 'schemas', 'acl-manifests.json'))
  const permissions = manifests['__app-acl__'].permissions
  const holders = Object.values(permissions)
    .filter((permission) => permission.commands.allow.includes('send_diagnostics_report'))
    .map((permission) => permission.identifier)
  assert.deepEqual(holders, ['diagnostics'])
  for (const command of ['prepare_diagnostics_report', 'send_diagnostics_report', 'save_diagnostics_report', 'close_diagnostics_report']) {
    assert.ok(permissions.diagnostics.commands.allow.includes(command), `${command} is not in the diagnostics permission`)
  }
  const main = JSON.parse(read('src-tauri', 'capabilities', 'default.json'))
  const quick = JSON.parse(read('src-tauri', 'capabilities', 'quick-access.json'))
  assert.deepEqual(main.windows, ['main'])
  assert.ok(main.permissions.includes('diagnostics'))
  assert.ok(!quick.permissions.includes('diagnostics'))
})

test('the window sends the held report without passing any content of its own', () => {
  const client = read('src', 'lib', 'diagnostics-report.ts')
  const calls = [...client.matchAll(/invoke(?:<[^>]*>)?\('send_diagnostics_report'([^)]*)\)/g)]
  assert.equal(calls.length, 1)
  assert.equal(calls[0][1], ', { reportId }', 'the window passes more than the report id to send_diagnostics_report')
  assert.doesNotMatch(client, /fetch\(|XMLHttpRequest|sendBeacon/)
  const view = read('src', 'lib', 'ui', 'DiagnosticsReportModal.svelte')
  assert.match(view, /<pre class="report-text"[^>]*>\{report\.text\}<\/pre>/)
  assert.match(view, /'Send to Sesame support'/)
  assert.match(view, /'Save to a file'/)
})

test('a report holds no more events than the support server accepts for how it will be tied', () => {
  const report = read('src-tauri', 'src', 'diagnostics', 'report.rs')
  const limit = (name) => Number(report.match(new RegExp(`pub const ${name}: usize = (\\d+);`))?.[1])
  assert.equal(limit('MAX_REPORT_EVENTS'), SERVER_MAX_EVENTS)
  assert.equal(limit('MAX_UNTIED_REPORT_EVENTS'), SERVER_MAX_UNTIED_EVENTS)
  const caps = braceBody(report, report.indexOf('pub fn max_events(self)'))
  assert.match(caps, /Self::Account => MAX_REPORT_EVENTS/)
  assert.match(caps, /Self::Anonymous \| Self::OwnServer \| Self::Unknown => MAX_UNTIED_REPORT_EVENTS/)
  const support = read('src-tauri', 'src', 'commands', 'support.rs')
  assert.match(braceBody(support, support.indexOf('pub(crate) fn prepare_in(')), /build_report_at\(&sources\.log, sync_state\.as_deref\(\), linkage\)/)
})
