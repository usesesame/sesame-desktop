import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import test from 'node:test'

// The extension checks its vendored copy from its own side; this asserts the
// half only this repository can see.
const root = process.cwd()
const canonical = join(root, 'src-tauri', 'contracts', 'browser', 'v1')
const cardCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v2')
const fillMatchCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v3')
const totpCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v4')
const capabilitiesCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v6')
const lookalikeCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v5')
const siteMatchCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v7')
const pendingPasswordCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v8')
const lockedAndSignupCanonical = join(root, 'src-tauri', 'contracts', 'browser', 'v9')

function json(path) {
  return JSON.parse(readFileSync(path, 'utf8'))
}

test('the published contract matches the implementation that serves it', () => {
  const contract = json(join(canonical, 'contract.json'))
  const vectors = json(join(canonical, 'vectors.json'))
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')

  assert.equal(contract.protocolVersion, 1)
  assert.equal(contract.compatibility.minimumHostProtocolVersion, 1)
  assert.equal(contract.compatibility.currentHostProtocolVersion, 1)
  assert.equal(vectors.protocolVersion, contract.protocolVersion)
  assert.equal(vectors.fictionalDataOnly, true)
  assert.match(rust, /pub const PROTOCOL_VERSION: u8 = 1;/)
  assert.match(rust, /pub const MAX_CREDENTIAL_FIELD_BYTES: usize = 4096;/)
})

test('only the current contract version of each message type is accepted', () => {
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')
  const v6 = json(join(capabilitiesCanonical, 'contract.json'))
  const v7 = json(join(siteMatchCanonical, 'contract.json'))
  const matrix = {
    capabilities: 6,
    activate: 1,
    identity: 1,
    save: 1,
    card: 2,
    totp: 4,
    fill: 7,
  }

  assert.deepEqual(v6.messageVersions, { ...matrix, fill: 5 })
  assert.deepEqual(v7.messageVersions, matrix)
  assert.deepEqual(v7.acceptedFillVersions, [5, 7])
  assert.match(
    rust,
    /"fill" => matches!\(\s*version,\s*LOOKALIKE_PROTOCOL_VERSION \| SITE_MATCH_PROTOCOL_VERSION\s*\)/,
  )
  assert.match(rust, /"totp" => version == TOTP_PROTOCOL_VERSION/)
  assert.match(rust, /"card" => version == CARD_PROTOCOL_VERSION/)
  assert.match(
    rust,
    /"save" \| "identity" \| "activate" => version == PROTOCOL_VERSION/,
  )
  assert.match(rust, /supported_protocol_version\(&self\.message_type, self\.version\)/)

  const directories = { 1: 'v1', 2: 'v2', 4: 'v4', 5: 'v5', 6: 'v6', 7: 'v7' }
  for (const [messageType, version] of Object.entries(matrix)) {
    const contract = json(join(root, 'src-tauri', 'contracts', 'browser', directories[version], 'contract.json'))
    assert.ok(
      contract.requestTypes.includes(messageType),
      `${messageType} is not declared on protocol ${version}`,
    )
  }
  assert.deepEqual(json(join(canonical, 'contract.json')).requestTypes, [
    'capabilities',
    'activate',
    'fill',
    'identity',
    'save',
  ])
  assert.equal(
    json(join(cardCanonical, 'contract.json')).compatibility.currentHostProtocolVersion,
    2,
  )
  assert.equal(
    json(join(totpCanonical, 'contract.json')).compatibility.currentHostProtocolVersion,
    4,
  )
  assert.match(
    rust,
    /"capabilities" => matches!\(\s*version,\s*CAPABILITIES_PROTOCOL_VERSION \| LOCKED_AND_SIGNUP_PROTOCOL_VERSION\s*\)/,
  )
  assert.match(rust, /pub const CAPABILITIES_PROTOCOL_VERSION: u8 = 6;/)
  const vectors = json(join(capabilitiesCanonical, 'vectors.json'))
  assert.equal(vectors.protocolVersion, 6)
  assert.ok(vectors.requestCases.some((entry) => !entry.valid && entry.message.version === 1))
  for (const entry of vectors.requestCases.filter((entry) => entry.valid)) {
    assert.equal(entry.message.type, 'capabilities')
    assert.equal(entry.message.version, matrix.capabilities)
  }
})

test('capabilities answer desktop availability only on a new tagged contract', () => {
  const schema = json(join(capabilitiesCanonical, 'response.schema.json'))
  const capabilities = schema.$defs.capabilities
  assert.deepEqual(capabilities.required, [
    'version',
    'type',
    'requestId',
    'installed',
    'desktopAvailable',
  ])
  assert.deepEqual(Object.keys(capabilities.properties), capabilities.required)
  assert.equal(capabilities.additionalProperties, false)

  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')
  assert.match(rust, /pub fn capabilities\(request_id: &str, desktop_available: bool\)/)
  assert.match(
    rust,
    /self\.desktop_available\.is_some\(\) && self\.locked\.is_none\(\)/,
  )

  const fill = readFileSync(join(root, 'src-tauri', 'src', 'browser_fill.rs'), 'utf8')
  const replies = readFileSync(
    join(root, 'src-tauri', 'sesame-app', 'src', 'application', 'browser_replies.rs'),
    'utf8',
  )
  const capabilitiesStart = replies.indexOf('fn capabilities_response(')
  assert.ok(capabilitiesStart >= 0, 'capabilities_response is missing from the application module')
  const capabilitiesBody = replies.slice(capabilitiesStart, replies.indexOf('\n}\n', capabilitiesStart))
  assert.match(capabilitiesBody, /BrowserResponse::capabilities\(&request\.request_id, true\)/, 'version 6 capabilities must keep reporting only desktop availability')
  assert.match(capabilitiesBody, /capabilities_carries_locked\(request\.version\)/, 'locked state must stay gated behind protocol v9')
  assert.match(fill, /"capabilities" => browser_replies::capabilities_response\(/, 'the pipe no longer answers capabilities through the application rule')
  const preApprovalSlices = [
    ['application/browser_replies.rs', replies, 'fn fill_response_in_state'],
    ['application/browser_replies.rs', replies, 'fn save_response_in_state'],
    ['application/browser_replies.rs', replies, 'fn card_response_in_state'],
    ['application/browser_replies.rs', replies, 'fn identity_response_in_state'],
    ['application/browser_replies.rs', replies, 'fn totp_response_in_state'],
  ]
  for (const [file, source, functionName] of preApprovalSlices) {
    const start = source.indexOf(functionName)
    const end = source.indexOf('fill_state.begin(', start)
    assert.ok(start >= 0 && end > start, `${file} does not declare ${functionName}`)
    assert.doesNotMatch(
      source.slice(start, end),
      /"multipleMatches"/,
      `${functionName} answers before approval with multipleMatches`,
    )
  }
  for (const name of [
    'fill_response_in_state',
    'save_response_in_state',
    'card_response_in_state',
    'identity_response_in_state',
    'totp_response_in_state',
    'complete_fill_in_state',
    'complete_save_in_state',
    'complete_card_in_state',
    'complete_identity_in_state',
    'complete_totp_in_state',
  ]) {
    assert.match(
      fill,
      new RegExp(`browser_replies::${name}\\(`),
      `browser_fill.rs does not call ${name}`,
    )
  }
})

test('the host implementation names no consumer of its protocol', () => {
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')
  assert.doesNotMatch(rust, /extensions[\\/]sesame|sesame-browser-extension/)
})

test('browser identity response contract is nested and regression-vectored', () => {
  const schema = json(join(canonical, 'response.schema.json'))
  const vectors = json(join(canonical, 'vectors.json'))
  const identity = schema.$defs.identity
  assert.deepEqual(identity.required, ['version', 'type', 'requestId', 'identity'])
  assert.equal(identity.additionalProperties, false)
  assert.ok(
    vectors.responseCases.some(
      (entry) => entry.hostValid === true && entry.message.type === 'identity' && entry.message.identity,
    ),
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) => entry.hostValid === false && entry.message.type === 'identity' && entry.message.email,
    ),
  )
})

test('card protocol v2 is HTTPS-only, card-only, and regression-vectored', () => {
  const contract = json(join(cardCanonical, 'contract.json'))
  const requestSchema = json(join(cardCanonical, 'request.schema.json'))
  const responseSchema = json(join(cardCanonical, 'response.schema.json'))
  const vectors = json(join(cardCanonical, 'vectors.json'))
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')

  assert.equal(contract.protocolVersion, 2)
  assert.deepEqual(contract.requestTypes, ['card'])
  assert.equal(contract.compatibility.minimumHostProtocolVersion, 2)
  assert.equal(contract.compatibility.currentHostProtocolVersion, 2)
  assert.deepEqual(contract.cardFieldKeys, [
    'cardholderName',
    'number',
    'expiryMonth',
    'expiryYear',
    'securityCode',
  ])
  assert.equal(requestSchema.properties.origin.pattern, '^https://[^/]+$')
  assert.ok(contract.responseTypes.includes('error'))

  const cardResponse = responseSchema.oneOf.find((branch) => branch.properties.type.const === 'card')
  assert.deepEqual(cardResponse.required, ['version', 'type', 'requestId', 'card'])
  assert.equal(cardResponse.additionalProperties, false)
  assert.equal(cardResponse.properties.card.additionalProperties, false)
  assert.deepEqual(Object.keys(cardResponse.properties.card.properties), contract.cardFieldKeys)
  assert.equal(vectors.protocolVersion, contract.protocolVersion)
  assert.equal(vectors.fictionalDataOnly, true)
  assert.ok(
    vectors.requestCases.some(
      (entry) => entry.valid === false && entry.name.includes('repeated fields'),
    ),
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) => entry.hostValid === false && entry.name.includes('extra field'),
    ),
  )
  assert.match(rust, /pub const CARD_PROTOCOL_VERSION: u8 = 2;/)
  assert.match(rust, /origin\.starts_with\("https:\/\/"\)/)
})

test('fill match protocol v3 reports the enforced rule and is regression-vectored', () => {
  const contract = json(join(fillMatchCanonical, 'contract.json'))
  const requestSchema = json(join(fillMatchCanonical, 'request.schema.json'))
  const responseSchema = json(join(fillMatchCanonical, 'response.schema.json'))
  const vectors = json(join(fillMatchCanonical, 'vectors.json'))
  const v1ResponseSchema = json(join(canonical, 'response.schema.json'))
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')

  assert.equal(contract.protocolVersion, 3)
  assert.deepEqual(contract.requestTypes, ['fill'])
  assert.deepEqual(contract.matchKinds, ['exact', 'wwwAlias'])
  assert.equal(contract.compatibility.minimumHostProtocolVersion, 3)
  assert.equal(contract.compatibility.currentHostProtocolVersion, 3)
  assert.equal(requestSchema.properties.version.const, 3)
  assert.equal(requestSchema.properties.type.const, 'fill')
  assert.deepEqual(responseSchema.$defs.matchKind.enum, contract.matchKinds)

  for (const name of ['fillBoth', 'fillUsername', 'fillPassword']) {
    assert.ok(responseSchema.$defs[name].required.includes('matchKind'), `${name} requires matchKind`)
  }
  assert.equal(v1ResponseSchema.$defs.fillBoth.required.includes('matchKind'), false)

  assert.equal(vectors.protocolVersion, contract.protocolVersion)
  assert.equal(vectors.fictionalDataOnly, true)
  for (const kind of contract.matchKinds) {
    assert.ok(
      vectors.responseCases.some(
        (entry) => entry.hostValid === true && entry.message.matchKind === kind,
      ),
      `no accepted vector reports ${kind}`,
    )
  }
  assert.ok(
    vectors.responseCases.some(
      (entry) => entry.hostValid === false && entry.message.matchKind === 'parentDomain',
    ),
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) => entry.hostValid === false && entry.message.version === 1,
    ),
  )
  assert.match(rust, /pub const FILL_MATCH_PROTOCOL_VERSION: u8 = 3;/)
  assert.match(rust, /fn valid_match_kind\(value: &str, version: u8\) -> bool/)
  assert.match(rust, /"exact" \| "wwwAlias"/)
})

test('lookalike protocol v5 warns with a bounded stored host and is regression-vectored', () => {
  const contract = json(join(lookalikeCanonical, 'contract.json'))
  const requestSchema = json(join(lookalikeCanonical, 'request.schema.json'))
  const responseSchema = json(join(lookalikeCanonical, 'response.schema.json'))
  const vectors = json(join(lookalikeCanonical, 'vectors.json'))
  const v3RequestSchema = json(join(fillMatchCanonical, 'request.schema.json'))
  const v3ResponseSchema = json(join(fillMatchCanonical, 'response.schema.json'))
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')

  assert.equal(contract.tag, 'browser-protocol-v5')
  assert.equal(contract.protocolVersion, 5)
  assert.deepEqual(contract.requestTypes, ['fill'])
  assert.deepEqual(contract.matchKinds, ['exact', 'wwwAlias'])
  assert.equal(contract.compatibility.minimumHostProtocolVersion, 5)
  assert.equal(contract.compatibility.currentHostProtocolVersion, 5)
  assert.equal(contract.compatibility.minimumExtensionProtocolVersion, 5)
  assert.equal(contract.compatibility.currentExtensionProtocolVersion, 5)
  assert.equal(requestSchema.properties.version.const, 5)
  assert.equal(requestSchema.properties.type.const, 'fill')
  assert.equal(requestSchema.additionalProperties, false)
  assert.deepEqual(requestSchema.required, ['version', 'type', 'requestId', 'origin'])
  assert.equal(requestSchema.properties.origin.maxLength, contract.limits.originBytes)
  assert.equal(v3RequestSchema.properties.version.const, 3)

  assert.deepEqual(
    responseSchema.oneOf.map((branch) => branch.$ref),
    [
      '#/$defs/fillBoth',
      '#/$defs/fillUsername',
      '#/$defs/fillPassword',
      '#/$defs/fillUnavailable',
      '#/$defs/lookalikeUnavailable',
      '#/$defs/error',
    ],
  )
  for (const name of ['fillBoth', 'fillUsername', 'fillPassword']) {
    assert.ok(responseSchema.$defs[name].required.includes('matchKind'), `${name} requires matchKind`)
    assert.equal(responseSchema.$defs[name].properties.version.const, 5)
  }
  assert.deepEqual(responseSchema.$defs.lookalikeUnavailable.required, [
    'version',
    'type',
    'requestId',
    'reason',
    'lookalike',
  ])
  assert.equal(responseSchema.$defs.lookalikeUnavailable.properties.reason.const, 'lookalike')
  assert.equal(responseSchema.$defs.lookalikeUnavailable.additionalProperties, false)
  assert.equal(responseSchema.$defs.lookalikeHost.minLength, 1)
  assert.equal(responseSchema.$defs.lookalikeHost.maxLength, contract.limits.lookalikeHostChars)
  assert.equal(responseSchema.$defs.fillUnavailable.properties.reason.$ref, '#/$defs/reason')
  assert.equal(responseSchema.$defs.reason.enum.includes('lookalike'), false)
  assert.deepEqual(
    [...responseSchema.$defs.reason.enum, 'lookalike'].sort(),
    contract.unavailableReasons.slice().sort(),
  )
  assert.equal(v3ResponseSchema.$defs.reason.enum.includes('lookalike'), false)

  assert.equal(vectors.protocolVersion, contract.protocolVersion)
  assert.equal(vectors.fictionalDataOnly, true)
  assert.ok(
    vectors.requestCases.some((entry) => entry.valid === false && entry.message.version === 4),
    'no vector refuses a fill request on protocol four',
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) =>
        entry.hostValid === true &&
        entry.message.reason === 'lookalike' &&
        entry.message.lookalike === 'apple.com',
    ),
    'no accepted vector reports the stored lookalike host',
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) =>
        entry.hostValid === false &&
        entry.message.reason === 'lookalike' &&
        entry.message.lookalike === undefined,
    ),
    'no vector refuses a lookalike reason without the host',
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) =>
        entry.hostValid === false &&
        entry.message.lookalike !== undefined &&
        entry.message.lookalike.length > contract.limits.lookalikeHostChars,
    ),
    'no vector refuses an over-bound lookalike host',
  )
  assert.ok(
    vectors.responseCases.some((entry) => entry.hostValid === false && entry.message.version === 3),
    'no vector refuses the lookalike reason on protocol three',
  )
  assert.match(rust, /pub const LOOKALIKE_PROTOCOL_VERSION: u8 = 5;/)
  assert.match(rust, /fn valid_lookalike_host\(value: &str\) -> bool/)
  assert.match(rust, /"multipleMatches"\s*\|\s*"lookalike"/)
})

test('totp protocol v4 derives a code only after an origin approval', () => {
  const contract = json(join(totpCanonical, 'contract.json'))
  const requestSchema = json(join(totpCanonical, 'request.schema.json'))
  const responseSchema = json(join(totpCanonical, 'response.schema.json'))
  const vectors = json(join(totpCanonical, 'vectors.json'))
  const v3RequestSchema = json(join(fillMatchCanonical, 'request.schema.json'))
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')

  assert.equal(contract.tag, 'browser-protocol-v4')
  assert.equal(contract.protocolVersion, 4)
  assert.deepEqual(contract.requestTypes, ['totp'])
  assert.equal(contract.compatibility.minimumHostProtocolVersion, 4)
  assert.equal(contract.compatibility.currentHostProtocolVersion, 4)
  assert.equal(contract.compatibility.minimumExtensionProtocolVersion, 4)
  assert.equal(contract.compatibility.currentExtensionProtocolVersion, 4)
  assert.equal(requestSchema.properties.version.const, 4)
  assert.equal(requestSchema.properties.type.const, 'totp')
  assert.equal(requestSchema.additionalProperties, false)
  assert.deepEqual(requestSchema.required, ['version', 'type', 'requestId', 'origin'])
  assert.equal(requestSchema.properties.origin.maxLength, contract.limits.originBytes)
  assert.equal(v3RequestSchema.properties.version.const, 3)

  assert.deepEqual(
    responseSchema.oneOf.map((branch) => branch.$ref),
    ['#/$defs/totp', '#/$defs/totpUnavailable', '#/$defs/error'],
  )
  assert.deepEqual(responseSchema.$defs.totp.required, ['version', 'type', 'requestId', 'code', 'remainingSeconds'])
  assert.equal(responseSchema.$defs.totp.additionalProperties, false)
  assert.equal(responseSchema.$defs.totp.properties.code.pattern, '^[0-9]{1,9}$')
  assert.equal(responseSchema.$defs.totp.properties.remainingSeconds.minimum, 1)
  assert.equal(responseSchema.$defs.totp.properties.remainingSeconds.maximum, 3600)
  assert.deepEqual(responseSchema.$defs.reason.enum, contract.unavailableReasons)
  assert.equal(responseSchema.$defs.totpUnavailable.additionalProperties, false)

  assert.equal(vectors.protocolVersion, contract.protocolVersion)
  assert.equal(vectors.fictionalDataOnly, true)
  assert.ok(
    vectors.requestCases.some((entry) => entry.valid === false && entry.message.version === 3),
    'no vector refuses a totp request on protocol three',
  )
  assert.ok(
    vectors.requestCases.some((entry) => entry.valid === false && entry.message.type === 'fill'),
    'no vector refuses a non-totp request on protocol four',
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) => entry.hostValid === true && entry.message.type === 'totp' && /^[0-9]{1,9}$/.test(entry.message.code),
    ),
    'no accepted vector carries a digits-only code',
  )
  assert.ok(
    vectors.responseCases.some((entry) => entry.hostValid === true && entry.message.type === 'totp-unavailable'),
    'no accepted vector reports totp-unavailable',
  )
  assert.ok(
    vectors.responseCases.some((entry) => entry.hostValid === false),
    'no rejected response vector',
  )
  assert.match(rust, /pub const TOTP_PROTOCOL_VERSION: u8 = 4;/)
  assert.match(rust, /fn valid_totp_code\(value: &str\) -> bool/)
  assert.match(rust, /self\.message_type != "totp" && !no_code/)
})

test('site match protocol v7 adds the site rule without reaching an older request', () => {
  const contract = json(join(siteMatchCanonical, 'contract.json'))
  const requestSchema = json(join(siteMatchCanonical, 'request.schema.json'))
  const responseSchema = json(join(siteMatchCanonical, 'response.schema.json'))
  const vectors = json(join(siteMatchCanonical, 'vectors.json'))
  const v5Contract = json(join(lookalikeCanonical, 'contract.json'))
  const v5ResponseSchema = json(join(lookalikeCanonical, 'response.schema.json'))
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')
  const replies = readFileSync(
    join(root, 'src-tauri', 'sesame-app', 'src', 'application', 'browser_replies.rs'),
    'utf8',
  )

  assert.equal(contract.tag, 'browser-protocol-v7')
  assert.equal(contract.protocolVersion, 7)
  assert.deepEqual(contract.requestTypes, ['fill'])
  assert.deepEqual(contract.matchKinds, ['exact', 'wwwAlias', 'site'])
  assert.deepEqual(v5Contract.matchKinds, ['exact', 'wwwAlias'])
  assert.deepEqual(v5ResponseSchema.$defs.matchKind.enum, ['exact', 'wwwAlias'])
  assert.equal(contract.compatibility.minimumHostProtocolVersion, 7)
  assert.equal(contract.compatibility.currentHostProtocolVersion, 7)
  assert.deepEqual(contract.unavailableReasons, v5Contract.unavailableReasons)
  assert.deepEqual(contract.limits, v5Contract.limits)
  assert.match(contract.bindings.matchKind, /private section/)
  assert.match(contract.bindings.loginRules, /version 5 request receives exact and wwwAlias matches only/)
  assert.equal(requestSchema.properties.version.const, 7)
  assert.equal(requestSchema.properties.type.const, 'fill')
  assert.equal(requestSchema.additionalProperties, false)
  assert.deepEqual(requestSchema.required, ['version', 'type', 'requestId', 'origin'])
  assert.deepEqual(responseSchema.$defs.matchKind.enum, contract.matchKinds)
  for (const name of ['fillBoth', 'fillUsername', 'fillPassword', 'fillUnavailable', 'lookalikeUnavailable', 'error']) {
    assert.equal(responseSchema.$defs[name].properties.version.const, 7, `${name} is not on version 7`)
    assert.equal(responseSchema.$defs[name].additionalProperties, false)
  }
  for (const name of ['fillBoth', 'fillUsername', 'fillPassword']) {
    assert.ok(responseSchema.$defs[name].required.includes('matchKind'), `${name} requires matchKind`)
  }

  assert.equal(vectors.protocolVersion, contract.protocolVersion)
  assert.equal(vectors.fictionalDataOnly, true)
  assert.ok(
    vectors.responseCases.some((entry) => entry.hostValid === true && entry.message.matchKind === 'site'),
    'no accepted vector reports the site rule',
  )
  assert.ok(
    vectors.responseCases.some(
      (entry) => entry.hostValid === false && entry.request.version === 5 && entry.message.matchKind === 'site',
    ),
    'no vector refuses the site rule on protocol five',
  )
  assert.ok(
    vectors.responseCases.some((entry) => entry.hostValid === true && entry.message.reason === 'lookalike'),
    'no vector keeps the lookalike warning on protocol seven',
  )
  assert.ok(
    vectors.requestCases.some((entry) => entry.valid === false && entry.message.version === 6),
    'no vector refuses a fill request on protocol six',
  )

  assert.match(rust, /pub const SITE_MATCH_PROTOCOL_VERSION: u8 = 7;/)
  assert.match(rust, /\(value == "site" && fill_carries_site_match\(version\)\)/)
  assert.match(rust, /include_str!\(\s*"\.\.\/\.\.\/contracts\/browser\/v7\/vectors\.json"\s*\)/)
  const fillStart = replies.indexOf('pub fn fill_response_in_state(')
  const fillBody = replies.slice(fillStart, replies.indexOf('fill_state.begin(', fillStart))
  assert.match(fillBody, /fill_carries_site_match\(request\.version\)/, 'fill offers site matches without checking the request version')
  const completeStart = replies.indexOf('pub fn complete_fill_in_state(')
  const completeBody = replies.slice(completeStart, replies.indexOf('\n}\n', completeStart))
  assert.match(completeBody, /login_match\(\s*entry,\s*&approval\.origin,\s*fill_carries_site_match\(request\.version\),?\s*\)/, 'the release no longer rechecks the rule under the vault lock')
})

test('the version 8 request schema enforces the size and username rules the host enforces', () => {
  const contract = json(join(pendingPasswordCanonical, 'contract.json'))
  const requestSchema = json(join(pendingPasswordCanonical, 'request.schema.json'))
  const vectors = json(join(pendingPasswordCanonical, 'vectors.json'))
  const { characters, passphraseWords } = contract.limits

  for (const name of ['change', 'create']) {
    const [rule] = requestSchema.$defs[name].allOf
    assert.deepEqual(rule.if, { properties: { style: { const: 'characters' } }, required: ['style'] })
    assert.deepEqual(rule.then.properties.size, characters, `${name} character bounds drifted`)
    assert.deepEqual(rule.else.properties.size, passphraseWords, `${name} passphrase bounds drifted`)
    for (const style of ['characters', 'passphrase']) {
      assert.ok(
        vectors.requestCases.some(
          (entry) =>
            entry.valid === false &&
            entry.message.type === name &&
            entry.message.style === style &&
            entry.message.size >= passphraseWords.minimum &&
            entry.message.size <= characters.maximum,
        ),
        `no vector refuses a ${name} size that only the ${style} bounds forbid`,
      )
    }
  }

  assert.deepEqual(requestSchema.$defs.pending.allOf, [
    { if: { required: ['username'] }, then: { properties: { action: { const: 'accepted' } } } },
  ])
  for (const action of contract.pendingActions.filter((action) => action !== 'accepted')) {
    assert.ok(
      vectors.requestCases.some(
        (entry) => entry.valid === false && entry.message.action === action && 'username' in entry.message,
      ),
      `no vector refuses a username with ${action}`,
    )
  }
})

test('protocol v9 reports lock state when running and returns chosen signup usernames only on v9', () => {
  const contract = json(join(lockedAndSignupCanonical, 'contract.json'))
  const requestSchema = json(join(lockedAndSignupCanonical, 'request.schema.json'))
  const responseSchema = json(join(lockedAndSignupCanonical, 'response.schema.json'))
  const vectors = json(join(lockedAndSignupCanonical, 'vectors.json'))
  const rust = readFileSync(join(root, 'src-tauri', 'sesame-app', 'src', 'browser_protocol.rs'), 'utf8')
  const fill = readFileSync(join(root, 'src-tauri', 'src', 'browser_fill.rs'), 'utf8')

  assert.equal(contract.tag, 'browser-protocol-v9')
  assert.equal(contract.protocolVersion, 9)
  assert.deepEqual(contract.requestTypes, ['capabilities', 'create'])
  assert.deepEqual(contract.acceptedCapabilitiesVersions, [6, 9])
  assert.deepEqual(contract.acceptedCreateVersions, [8, 9])
  assert.equal(requestSchema.$defs.capabilities.properties.version.const, 9)
  assert.equal(requestSchema.$defs.create.properties.version.const, 9)
  assert.equal(requestSchema.$defs.create.additionalProperties, false)
  assert.equal(responseSchema.$defs.capabilitiesRunning.properties.locked.type, 'boolean')
  assert.equal('locked' in responseSchema.$defs.capabilitiesOffline.properties, false)
  assert.equal(responseSchema.$defs.created.properties.username.$ref, '#/$defs/credential')
  assert.equal(responseSchema.$defs.created.additionalProperties, false)
  assert.equal(vectors.protocolVersion, 9)
  assert.equal(vectors.fictionalDataOnly, true)
  assert.ok(vectors.responseCases.some((entry) => entry.hostValid === true && entry.message.locked === true))
  assert.ok(vectors.responseCases.some((entry) => entry.hostValid === false && entry.message.desktopAvailable === false && 'locked' in entry.message))
  assert.ok(vectors.responseCases.some((entry) => entry.hostValid === true && entry.message.type === 'created' && entry.message.username))
  assert.ok(vectors.responseCases.some((entry) => entry.hostValid === false && entry.request.version === 8 && entry.message.type === 'created' && entry.message.username))
  assert.match(rust, /pub const LOCKED_AND_SIGNUP_PROTOCOL_VERSION: u8 = 9;/)
  assert.match(rust, /include_str!\(\s*"\.\.\/\.\.\/contracts\/browser\/v9\/vectors\.json"\s*\)/)
  assert.match(fill, /wait_for_browser_unlock\(/)
})
