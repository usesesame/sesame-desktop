import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')

const NAME = /^[a-z0-9][a-z0-9_.:-]{0,47}$/
const SESSION = /^[A-Za-z0-9_-]{8,32}$/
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

test('every name the desktop can log passes the rules the support server applies', () => {
  const diagnostics = read('src-tauri', 'sesame-app', 'src', 'diagnostics', 'mod.rs')
  assert.match(read('src-tauri', 'src', 'diagnostics', 'report.rs'), /pub use sesame_app::diagnostics::\*/)
  assert.match(read('src-lattice', 'src', 'diagnostics.rs'), /use sesame_app::diagnostics::\{/)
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

