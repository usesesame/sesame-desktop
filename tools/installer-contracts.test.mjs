import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'
import { unexpectedRegistryOperations } from './installer-registry-allowlist.mjs'

// Salvaged from the former monorepo workspace suite when the products split.
// These read only files this repository owns.

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const read = (...parts) => readFileSync(join(root, ...parts), 'utf8')

test('the version gate supports a Cargo workspace before the desktop package', () => {
  const cargo = read('src-tauri', 'Cargo.toml')
  assert.match(cargo, /^\[workspace\]$/m)
  assert.match(cargo, /^\[package\]$/m)
  assert.doesNotThrow(() => {
    execFileSync(process.execPath, [join(root, 'tools', 'version-contract.mjs'), 'check'], {
      cwd: root,
      encoding: 'utf8',
    })
  })
})

test('the installer owns its own template and never offers to delete app data', () => {
  // Stock Tauri 2.11.4 NSIS "Delete app data" checkbox recursively deletes %LOCALAPPDATA%, which holds the live vault and every backup.
  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  assert.equal(config.bundle.windows.nsis.template, 'nsis/installer.nsi')
  assert.equal(config.bundle.windows.allowDowngrades, false)
  assert.equal(config.bundle.windows.webviewInstallMode.type, 'embedBootstrapper')
  assert.equal(config.bundle.windows.webviewInstallMode.silent, true)

  const installer = read('src-tauri', 'nsis', 'installer.nsi')

  assert.match(installer, /Derived from the Tauri 2\.11\.4 stock template/)

  const code = installer
    .split('\n')
    .filter((line) => !/^\s*;/.test(line))
    .join('\n')

  assert.doesNotMatch(code, /deleteAppData/i)
  assert.doesNotMatch(code, /DeleteAppDataCheckbox/)
  assert.doesNotMatch(code, /__NSD_CheckBox/)
  assert.doesNotMatch(code, /BM_GETCHECK/)

  assert.doesNotMatch(code, /rmdir\s+\/r(?![a-z])/i)

  assert.doesNotMatch(code, /\$APPDATA\\\$\{BUNDLEID\}/)
  assert.doesNotMatch(code, /\$LOCALAPPDATA\\\$\{BUNDLEID\}/)

  assert.match(code, /\$\{If\} \$\{Silent\}\s*\$\{AndIf\} \$R0 = 0\s*Goto reinst_done/)
  assert.match(code, /\$\{ElseIf\} \$R0 = -1[\s\S]*SetErrorLevel 3\s*Quit[\s\S]*!insertmacro MUI_HEADER_TEXT/)
  assert.match(code, /Section EarlyChecks[\s\S]*SetErrorLevel 3\s*Quit[\s\S]*SectionEnd/)
})

test('the installer fills in every value its messages show', () => {
  const code = read('src-tauri', 'nsis', 'installer.nsi')
    .split('\n')
    .filter((line) => !/^\s*;/.test(line))
    .join('\n')

  assert.doesNotMatch(code, /\$\(webview2DownloadError\)/)

  const messages = [
    ['$(olderOrUnknownVersionInstalled)', 'ExistingVersionKind', /StrCpy \$ExistingVersionKind "\$\((?:older|unknown)\)"/g, 2],
    ['$(webview2InstallError)', 'Webview2InstallExitCode', /ExecWait .* \$Webview2InstallExitCode$/gm, 2],
  ]
  for (const [message, variable, assignment, expected] of messages) {
    assert.match(code, new RegExp(`^Var ${variable}$`, 'm'))
    const assigned = [...code.matchAll(assignment)].map((match) => match.index)
    assert.equal(assigned.length, expected, `${variable} is not set everywhere it should be`)
    const shown = code.indexOf(message)
    assert.ok(shown > assigned[0], `${message} is shown before ${variable} is set`)
  }
})

test('an uninstall from Windows Settings runs its copy from Program Files', () => {
  const lines = instructions(read('src-tauri', 'nsis', 'installer.nsi'))
  const macro = (name) => {
    const start = lines.indexOf(`!macro ${name}`)
    assert.ok(start >= 0, `${name} was not found, so this contract read nothing`)
    return lines.slice(start + 1, lines.indexOf('!macroend', start))
  }

  assert.deepEqual(lines.filter((line) => /"\w*UninstallString"/.test(line) && line.startsWith('Write')), [
    String.raw`WriteRegStr SHCTX "${'$'}{UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\" /WINDOWS _?=$INSTDIR"`,
    String.raw`WriteRegStr SHCTX "${'$'}{UNINSTKEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /WINDOWS /S _?=$INSTDIR"`,
  ])

  const start = macro('SESAME_LEAVE_INSTALL_FOLDER_TO_UNINSTALL')
  assert.equal(start[1], "System::Call 'kernel32::GetCommandLine() t .r0'")
  assert.equal(start[2], '${GetOptions} $0 "/WINDOWS" $1')
  for (const option of ['/S', '/P', '/UPDATE']) {
    assert.ok(start.includes(`\${GetOptions} $0 "${option}" $1`) && start.includes(`StrCpy $2 "$2 ${option}"`), `${option} is not passed on`)
  }
  assert.ok(start.includes('StrCpy $3 "$PROGRAMFILES64\\${PRODUCTNAME}-uninstall-$0"'))
  assert.deepEqual(start.filter((line) => /\bExec\w* '/.test(line)), [String.raw`Exec '"$3\uninstall-copy.exe"$2 _?=$EXEDIR'`])

  const body = functionBody(read('src-tauri', 'nsis', 'installer.nsi'), 'un.onInit')
  assert.equal(body[1], '!insertmacro SESAME_LEAVE_INSTALL_FOLDER_TO_UNINSTALL')

  const section = lines.slice(lines.indexOf('Section Uninstall'))
  const removal = section.indexOf('!insertmacro SESAME_REMOVE_UNINSTALLER')
  assert.equal(section[removal - 1], '${If} $SesameProgramLeft <> 1')
  assert.ok(section.slice(removal).includes('DeleteRegKey HKLM "${UNINSTKEY}"'), 'the uninstall key goes before the uninstaller')
  assert.ok(!section.includes(String.raw`Delete "$INSTDIR\uninstall.exe"`))
})

test('the installer pins the install directory instead of offering a choice', () => {
  const installer = read('src-tauri', 'nsis', 'installer.nsi')
  const code = installer
    .split('\n')
    .filter((line) => !/^\s*;/.test(line))
    .join('\n')

  assert.doesNotMatch(code, /MUI_PAGE_DIRECTORY/)
  assert.doesNotMatch(code, /RestorePreviousInstallLocation/)
  assert.doesNotMatch(code, /\$\{GetOptions\}\s+\$CMDLINE\s+"\/D/i)
  assert.doesNotMatch(code, /(?:ReadRegStr|ReadINIStr)\s+\$INSTDIR/)

  const onInit = code.match(/Function \.onInit\b([\s\S]*?)FunctionEnd/)
  assert.ok(onInit, 'the installer has no .onInit function, so this contract read nothing')
  assert.doesNotMatch(onInit[1], /\$INSTDIR\s*(?:==|!=)/)
  assert.match(
    onInit[1],
    /!if "\$\{INSTALLMODE\}" == "perMachine"\s*\n\s*StrCpy \$INSTDIR "\$PROGRAMFILES64\\\$\{PRODUCTNAME\}"/,
  )

  const assignments = [...code.matchAll(/StrCpy\s+\$INSTDIR\s+("[^"]*"|\S+)/g)].map((match) => match[1])
  assert.deepEqual(assignments, ['"$PROGRAMFILES64\\${PRODUCTNAME}"', '"$LOCALAPPDATA\\${PRODUCTNAME}"'])
})

test('the installer only runs a pre-existing uninstaller from an administrator-owned location', () => {
  const installer = read('src-tauri', 'nsis', 'installer.nsi')
  const code = installer
    .split('\n')
    .filter((line) => !/^\s*;/.test(line))
    .join('\n')

  const reinstall = code.match(/reinst_uninstall:([\s\S]*?)reinst_done:/)
  assert.ok(reinstall, 'reinst_uninstall was not found, so this contract read nothing')
  const block = reinstall[1]

  const recorded = block.search(/ReadRegStr \$4 SHCTX "\$\{MANUPRODUCTKEY\}" ""/)
  const canonical = block.search(/GetFullPathName \$R5 "\$4"/)
  assert.ok(recorded >= 0, 'the reinstall flow no longer reads the recorded old install directory')
  assert.ok(canonical > recorded, 'the recorded directory is not canonicalized before the trust check')
  assert.doesNotMatch(block, /StrCpy \$R3 \$4 /, 'the trust check reads the raw recorded directory')

  const prefixCheck = (name) =>
    String.raw`StrLen \$R0 "\$${name}"\s*\n\s*IntOp \$R0 \$R0 \+ 1\s*\n\s*StrCpy \$R3 \$R5 \$R0\s*\n\s*\$\{If\} \$R3 == "\$${name}\\"`
  const root64 = block.search(new RegExp(prefixCheck('PROGRAMFILES64')))
  const root32 = block.search(new RegExp(prefixCheck('PROGRAMFILES')))
  assert.ok(root64 > canonical, 'the trust check no longer matches $PROGRAMFILES64 on the canonical path')
  assert.ok(root32 > canonical, 'the trust check no longer matches $PROGRAMFILES on the canonical path')

  const gate = block.search(/\$\{If\} \$R2 = 1/)
  assert.ok(gate >= 0, 'the recorded uninstaller launch is not gated on a trust result')
  assert.ok(root64 < gate && root32 < gate, 'the launch is gated before both trust roots are checked')

  const branches = block.match(/\$\{If\} \$R2 = 1\s*\n([\s\S]*?)\n {6}\$\{Else\}\s*\n([\s\S]*?)\n {6}\$\{EndIf\}/)
  assert.ok(branches, 'the trust result has no trusted and untrusted branches')
  const [, trusted, untrusted] = branches

  assert.match(trusted, /StrCpy \$R1 '"\$R5\\uninstall\.exe"'/, 'the trusted branch does not run the uninstaller from the checked directory')
  assert.match(trusted, /StrCpy \$R1 "\$R1 _\?=\$R5"/)
  assert.match(trusted, /ExecWait '\$R1' \$0/, 'the trusted branch no longer runs the old uninstaller')
  assert.match(
    trusted,
    /\$\{If\} \$0 = 0[\s\S]*?\$\{AndIf\} \$R5 != \$INSTDIR[\s\S]*?Delete "\$R5\\uninstall\.exe"[\s\S]*?RMDir "\$R5"/,
    'the trusted branch no longer removes the leftover old uninstaller',
  )

  assert.doesNotMatch(untrusted, /Exec|RunAsUser|Delete|RMDir|Rename/i, 'the untrusted branch must neither run nor remove anything')
})

test('Windows executables use a safe DLL search order and install per-machine', () => {
  const cargo = read('src-tauri', 'Cargo.toml')
  const desktop = read('src-tauri', 'src', 'lib.rs')
  const policy = read('src-tauri', 'sesame-platform', 'src', 'dll_search.rs')
  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  const template = read('src-tauri', 'nsis', 'installer.nsi')

  assert.match(cargo, /Win32_System_LibraryLoader/)
  assert.match(policy, /SetDefaultDllDirectories\(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS\)/)
  assert.match(policy, /std::io::Error::last_os_error\(\)/)
  assert.match(desktop, /pub fn run\(\) \{[\s\S]*?dll_search::harden_process\(\)[\s\S]*?prepare_release_webview_environment\(\)/)
  assert.match(desktop, /pub fn run_browser_host\(\) \{[\s\S]*?dll_search::harden_process\(\)[\s\S]*?browser_host::run\(\)/)
  for (const program of ['main.rs', 'bin/sesame-lattice-cli.rs', 'bin/sesame-lattice-browser-host.rs']) {
    assert.match(read('src-lattice', 'src', program), /^#\[global_allocator\]\s+static ALLOCATOR: WipingAllocator = /m, program)
  }
  assert.match(read('src-lattice', 'src', 'main.rs'), /fn main\(\)[^{]*\{\s+if sesame_lattice::dll_search::harden_process\(\)[\s\S]*?remove_certificate_overrides\(\);[\s\S]*?crash_protection::harden_process\(\)[\s\S]*?launcher::run\(\)/)
  assert.equal(config.bundle.windows.nsis.installMode, 'perMachine')
  assert.match(template, /!if "\$\{INSTALLMODE\}" == "perMachine"\s*\n {2}RequestExecutionLevel admin/)
})

test('the Windows uninstaller removes only Sesame native-host registration', () => {
  const config = JSON.parse(read('src-tauri', 'tauri.conf.json'))
  assert.equal(config.bundle.windows.nsis.installerHooks, 'nsis/native-host-uninstall.nsh')
  const hook = read('src-tauri', 'nsis', 'native-host-uninstall.nsh')
  assert.match(hook, /NSIS_HOOK_PREUNINSTALL/)
  assert.match(hook, /\$UpdateMode <> 1/)
  assert.match(hook, /ExecWait '"\$INSTDIR\\sesame-browser-host\.exe" unregister'/)
  assert.doesNotMatch(hook, /vault\.sesame|backups|recovery|RmDir|DeleteRegKey|DeleteRegValue|HKCU/i)
  assert.deepEqual(unexpectedRegistryOperations(hook), [])
})

test('the hook allowlist refuses every machine registry operation', () => {
  const allowed = 'WriteRegStr SHCTX "${MANUPRODUCTKEY}" "${SESAME_PATH_STATUS_VALUE}" "$0"'
  assert.deepEqual(unexpectedRegistryOperations(allowed), [])
  for (const line of [
    'ReadRegStr $R0 HKLM "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment" "Path"',
    'WriteRegExpandStr HKEY_LOCAL_MACHINE "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment" "Path" "$R1"',
    'WriteRegStr hkey_local_machine "Software\\Fictional" "Value" "1"',
    'WriteRegStr SHCTX "${MANUPRODUCTKEY}" "Other" "1"',
    'WriteRegStr SHCTX "${MANUPRODUCTKEY}" "${SESAME_PATH_STATUS_VALUE}" "$1"',
    "System::Call 'advapi32::RegSetValueExW(p 0x80000002, w \"Software\\Fictional\")'",
    'DeleteRegValue HKLM "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment" "Path"',
  ]) {
    assert.equal(unexpectedRegistryOperations(line).length, 1, line)
  }
})

test('installer lifecycle evidence scripts emit and compare file rows', { timeout: 30_000 }, (t) => {
  const collectorPath = join(root, 'tools', 'collect-installer-lifecycle-evidence.ps1')
  const comparerPath = join(root, 'tools', 'compare-installer-lifecycle-evidence.ps1')
  const collector = readFileSync(collectorPath, 'utf8')
  const comparer = readFileSync(comparerPath, 'utf8')

  assert.match(collector, /\[pscustomobject\]\[ordered\]@\{/)
  assert.match(collector, /relativePath\s*=/)
  assert.match(collector, /sha256\s*=/)
  assert.match(comparer, /missing required column/)
  assert.match(collector, /GetValue\('Path', \$null, \[Microsoft\.Win32\.RegistryValueOptions\]::DoNotExpandEnvironmentNames\)/, 'the collector must record the machine Path as stored, without expanding it')
  assert.match(collector, /GetValueKind\('Path'\)/)
  assert.match(collector, /'machine-path\.json'/)
  assert.match(collector, /\$excludedDataRoots = @\('EBWebView', 'quick-access-webview', 'logs'\)/, 'only the WebView2 profiles and the logs may be left out of the data comparison')
  assert.match(collector, /if \(-not \(Test-HeldByAnotherProcess \$_\.Exception\)\) \{ throw \}\s+\$status = 'locked'/, 'a file another process holds open must be recorded as locked, and every other error must still stop the collector')
  assert.match(collector, /\$code -eq 32 -or \$code -eq 33/)
  assert.match(comparer, /\$old\.status -eq 'locked' -or \$new\.status -eq 'locked'\) \{\s+\[pscustomobject\]\[ordered\]@\{ relativePath = \$path; status = 'Unverified'/, 'a locked file must be reported as unverified, never as unchanged')
  assert.match(collector, /-Name 'TerminalPathAdded'/)
  assert.match(comparer, /\$changes = @\(foreach/)

  if (process.platform !== 'win32') {
    t.skip('PowerShell behavior contract runs on Windows')
    return
  }

  const scratch = mkdtempSync(join(tmpdir(), 'sesame-evidence-contract-'))
  try {
    const localAppData = join(scratch, 'local-app-data')
    const dataRoot = join(localAppData, 'app.usesesame.desktop')
    const outputRoot = join(scratch, 'evidence')
    mkdirSync(dataRoot, { recursive: true })
    writeFileSync(join(dataRoot, 'vault.sesame'), 'fictional-vault-state-one')
    mkdirSync(join(dataRoot, 'EBWebView'), { recursive: true })
    mkdirSync(join(dataRoot, 'logs'), { recursive: true })
    mkdirSync(join(dataRoot, 'native-messaging'), { recursive: true })
    writeFileSync(join(dataRoot, 'EBWebView', 'volatile-cache'), 'changes while the app runs')
    mkdirSync(join(dataRoot, 'quick-access-webview', 'EBWebView', 'Default'), { recursive: true })
    writeFileSync(join(dataRoot, 'quick-access-webview', 'EBWebView', 'Default', 'DIPS'), 'fictional profile state')
    writeFileSync(join(dataRoot, 'logs', 'sesame.log'), 'fictional diagnostic')
    writeFileSync(join(dataRoot, 'native-messaging', 'app.usesesame.browser.json'), '{}')

    const collect = (label) => {
      const output = execFileSync(
        'powershell.exe',
        ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', collectorPath, '-Label', label, '-OutputRoot', outputRoot],
        { cwd: root, encoding: 'utf8', env: { ...process.env, LOCALAPPDATA: localAppData } },
      )
      return output.trim().split(/\r?\n/).at(-1)
    }

    const before = collect('before')
    const policy = JSON.parse(readFileSync(join(before, 'collector-policy.json'), 'utf8').replace(/^\uFEFF/, ''))
    const manifest = readFileSync(join(before, 'data-files.csv'), 'utf8')
    assert.match(manifest, /"relativePath","length","lastWriteTimeUtc","sha256"/)
    assert.match(
      manifest,
      /"vault\.sesame"/,
      `the manifest has no vault row. The collector read ${policy.dataRoot} from LOCALAPPDATA`,
    )
    assert.match(
      manifest,
      /"native-messaging\\app\.usesesame\.browser\.json"/,
      `the manifest has no native host manifest row. The collector read ${policy.dataRoot}`,
    )
    assert.doesNotMatch(manifest, /EBWebView|quick-access-webview|sesame\.log/)
    assert.match(manifest, /"vault\.sesame","\d+","[^"]+","[0-9a-f]{64}","hashed"/)
    assert.doesNotMatch(manifest, /"Count","Keys","Values"/)
    assert.deepEqual(policy.excludedTopLevelRoots, ['EBWebView', 'quick-access-webview', 'logs'])
    const nativeHost = JSON.parse(readFileSync(join(before, 'native-host-state.json'), 'utf8').replace(/^\uFEFF/, ''))
    assert.equal(nativeHost.manifestExists, true)

    writeFileSync(join(dataRoot, 'vault.sesame'), 'fictional-vault-state-two')
    const after = collect('after')
    const comparison = join(scratch, 'comparison.csv')
    execFileSync(
      'powershell.exe',
      ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', comparerPath, '-Before', before, '-After', after, '-OutputPath', comparison],
      { cwd: root, encoding: 'utf8' },
    )
    assert.match(readFileSync(comparison, 'utf8'), /"vault\.sesame","Changed"/)
  } finally {
    rmSync(scratch, { recursive: true, force: true })
  }
})

test('the installer never launches an executable through an unquoted path', () => {
  const installer = read('src-tauri', 'nsis', 'installer.nsi')
  const code = installer
    .split('\n')
    .filter((line) => !/^\s*;/.test(line))
    .join('\n')

  const launches = [...code.matchAll(/^\s*ExecWait\s+(.+)$/gm)].map((match) => match[1].trim())
  assert.ok(launches.length > 0, 'no ExecWait lines were found, so this contract read nothing')
  for (const launch of launches) {
    const quotedExecutable = /^['"`]?"\$\w+"/.test(launch)
    const wholeCommandInOneVariable = /^['"`]\$\w+['"`]\s*\$\d$/.test(launch)
    assert.ok(
      quotedExecutable || wholeCommandInOneVariable,
      `ExecWait launches an executable through an unquoted path: ${launch}`,
    )
  }
})

const instructions = (script) => script
  .split('\n')
  .map((line) => line.trim())
  .filter((line) => line && !line.startsWith(';'))

const functionBody = (script, name) => {
  const lines = instructions(script)
  const start = lines.indexOf(`Function ${name}`)
  assert.ok(start >= 0, `${name} was not found, so this contract read nothing`)
  return lines.slice(start + 1, lines.indexOf('FunctionEnd', start))
}

test('the elevated installer and uninstaller load plugins only from a folder under Program Files', () => {
  const template = read('src-tauri', 'nsis', 'installer.nsi')
  const lines = instructions(template)
  const start = lines.indexOf('!macro SESAME_USE_PROTECTED_PLUGINS_FOLDER')
  assert.ok(start >= 0, 'the template no longer moves its plugins folder')
  assert.deepEqual(lines.slice(start + 1, lines.indexOf('!macroend', start)), [
    '!if "${INSTALLMODE}" == "perMachine"',
    'UnsafeStrCpy $TEMP "$PROGRAMFILES64"',
    '!endif',
    'InitPluginsDir',
  ])
  for (const name of ['.onInit', 'un.onInit']) {
    assert.equal(functionBody(template, name)[0], '!insertmacro SESAME_USE_PROTECTED_PLUGINS_FOLDER', `${name} runs something before it protects the plugins folder`)
  }

  const standalone = read('src-lattice', 'ui', 'packaging', 'windows', 'installer.nsi')
  for (const name of ['.onInit', 'un.onInit']) {
    assert.deepEqual(functionBody(standalone, name).slice(0, 2), ['UnsafeStrCpy $TEMP "$PROGRAMFILES64"', 'InitPluginsDir'], `${name} of the native installer`)
  }

  for (const [script, hooks] of [[template, read('src-tauri', 'nsis', 'native-host-uninstall.nsh')], [standalone, '']]) {
    const uses = instructions(`${script}\n${hooks}`).filter((line) => /\$TEMP\b|%TEMP%|GetTempFileName|\$EXEDIR/i.test(line))
    const expected = script === standalone
      ? ['UnsafeStrCpy $TEMP "$PROGRAMFILES64"', 'UnsafeStrCpy $TEMP "$PROGRAMFILES64"']
      : ['UnsafeStrCpy $TEMP "$PROGRAMFILES64"', String.raw`Exec '"$3\uninstall-copy.exe"$2 _?=$EXEDIR'`]
    assert.deepEqual(uses, expected, 'an elevated script touches a folder the user can write')
  }
})

test('the elevated installer runs the WebView2 setup it carries, from the protected folder', () => {
  const lines = instructions(read('src-tauri', 'nsis', 'installer.nsi'))
  const section = lines.slice(lines.indexOf('Section WebView2'), lines.indexOf('Section Install'))
  assert.ok(section.length > 10, 'the WebView2 section was not found, so this contract read nothing')

  const extracted = section.filter((line) => line.startsWith('File ')).map((line) => line.match(/^File "\/oname=([^"]+)"/)?.[1])
  assert.deepEqual(extracted, ['$PLUGINSDIR\\MicrosoftEdgeWebview2Setup.exe', '$PLUGINSDIR\\MicrosoftEdgeWebView2RuntimeInstaller.exe'])
  const launched = section.filter((line) => /^StrCpy \$6 /.test(line)).map((line) => line.match(/"([^"]+)"/)[1])
  assert.deepEqual(launched, extracted, 'the installer launches a file other than the one it extracted')

  assert.ok(!lines.some((line) => /NSISdl|inetc|https?:\/\//i.test(line)), 'the installer downloads a file')
  const download = section.indexOf('!if "${INSTALLWEBVIEW2MODE}" == "downloadBootstrapper"')
  assert.ok(download >= 0, 'the download mode is no longer refused')
  assert.match(section[download + 1], /^!error /)
  assert.equal(section[download + 2], '!endif')
})

test('the installer closes only programs that run from the installed app file', () => {
  const lines = instructions(read('src-tauri', 'nsis', 'installer.nsi'))
  const macroBody = (name) => {
    const start = lines.findIndex((line) => line.startsWith(`!macro ${name} `))
    assert.ok(start >= 0, `${name} was not found, so this contract read nothing`)
    return lines.slice(start + 1, lines.indexOf('!macroend', start))
  }

  assert.ok(!lines.some((line) => /CheckIfAppIsRunning|RestartManager_Shutdown|TerminateProcess|taskkill|KillProcess/i.test(line)), 'the installer closes programs in another way')
  assert.equal(lines.filter((line) => line.includes('RmShutdown')).length, 1)

  const found = macroBody('SESAME_FIND_RUNNING_APP')
  assert.equal(found[found.indexOf('StrCpy $R1 "${executablePath}"') + 1], '!insertmacro SESAME_RESOLVE_PATH $R1')
  assert.ok(found.includes('!insertmacro SESAME_RESOLVE_PATH $R3'), 'the two paths are compared in different forms')
  const same = found.indexOf('${AndIf} $R3 == $R1')
  assert.equal(found[same - 1], '${If} $R1 != ""')
  assert.deepEqual(found.slice(same + 1, same + 6), [
    'IntOp $1 $5 * ${SYSSIZEOF_RM_UNIQUE_PROCESS}',
    '${IntPtrOp} $1 $R2 + $1',
    "System::Call '*$1(i r7, i r8, i r9)'",
    'IntOp $5 $5 + 1',
    '${EndIf}',
  ], 'a process is recorded without its start time or without the path check')
  assert.equal(found.filter((line) => line === 'IntOp $5 $5 + 1').length, 1)

  const closed = macroBody('SESAME_CLOSE_RUNNING_APP')
  const shutdown = closed.findIndex((line) => line.includes('RmShutdown'))
  assert.deepEqual(closed.slice(shutdown - 4, shutdown), [
    '!insertmacro RestartManager_StartSession $R0',
    '${If} $R0 != ""',
    "System::Call 'RSTRTMGR::RmRegisterResources(i $R0, i 0, p 0, i r5, p R2, i 0, p 0) i .r0'",
    '${If} $0 = 0',
  ], 'the session that closes programs knows more than the processes of the app')
  const answers = (body) => body.filter((line) => line.startsWith('StrCpy $R4 '))
  assert.deepEqual(answers(closed.slice(0, closed.indexOf('${Do}'))), ['StrCpy $R4 ""'], 'the question is skipped because of what an earlier page left behind')
  assert.equal(answers(closed).length, 2, 'the question can come back')
  assert.ok(!found.some((line) => line.includes('$R4')), 'looking for the app overwrites the answer')
  assert.deepEqual(closed.slice(closed.indexOf('${If} $5 > 0'), shutdown - 4), [
    '${If} $5 > 0',
    '${If} $R4 == ""',
    '${AndIfNot} ${Silent}',
    '${AndIf} $PassiveMode <> 1',
    'MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "Sesame is open. Choose OK to close it and continue." /SD IDOK IDOK sesame_close_running_app',
    'System::Free $R2',
    'Abort "Sesame is open, so nothing was changed."',
    'sesame_close_running_app:',
    '${EndIf}',
    'StrCpy $R4 "asked"',
  ], 'an open app closes without the question, after Cancel, or an update stops to ask')

  const uses = lines.filter((line) => line.startsWith('!insertmacro SESAME_CLOSE_RUNNING_APP '))
  assert.deepEqual(uses, ['replace', 'remove'].map((action) => `!insertmacro SESAME_CLOSE_RUNNING_APP "$INSTDIR\\\${MAINBINARYNAME}.exe" ${action}`))
  const install = lines.slice(lines.indexOf('Section Install'), lines.indexOf('Section Uninstall'))
  const uninstall = lines.slice(lines.indexOf('Section Uninstall'))
  assert.deepEqual(uninstall.slice(1, 5), ['!ifmacrodef NSIS_HOOK_PREUNINSTALL', '!insertmacro NSIS_HOOK_PREUNINSTALL', '!endif', uses[1]], 'the uninstall changes something before it knows that the app file can go')
  const copied = install.indexOf('File "${MAINBINARYSRCPATH}"')
  assert.deepEqual(install.slice(copied - 2, copied + 2), [uses[0], 'AllowSkipFiles off', 'File "${MAINBINARYSRCPATH}"', 'AllowSkipFiles on'], 'the app file is copied before it is free, or can be skipped')
})

test('no command the elevated installer runs comes from the registry of the current user', () => {
  const lines = instructions(read('src-tauri', 'nsis', 'installer.nsi'))
  const reads = lines.filter((line) => /^ReadReg\w+ \$\w+ (?:HKCU|HKEY_CURRENT_USER)\b/i.test(line))
  assert.deepEqual(reads, ['ReadRegStr $4 HKCU "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2APPGUID}" "pv"'])
  assert.ok(!lines.some((line) => /^Exec\w*\b.*\$4/.test(line) || /^StrCpy \$(?:6|R1) .*\$4/.test(line)), 'the version the user can write reaches a command')
})

const bundlerStrings = [
  'addOrReinstall', 'alreadyInstalled', 'alreadyInstalledLong', 'appRunning', 'appRunningOkKill', 'chooseHowToInstall',
  'chooseMaintenanceOption', 'createDesktop', 'deleteAppData', 'dontUninstall', 'dontUninstallDowngrade', 'failedToKillApp',
  'installingWebview2', 'newerVersionInstalled', 'noPermissionToCloseApp', 'older', 'olderOrUnknownVersionInstalled',
  'silentDowngrades', 'unableToUninstall', 'uninstallApp', 'uninstallBeforeInstalling', 'unknown', 'webview2AbortError',
  'webview2DownloadError', 'webview2Downloading', 'webview2DownloadSuccess', 'webview2InstallError', 'webview2InstallSuccess',
]

test('every text the installer shows is defined by its template or by the Tauri bundler', () => {
  const lines = instructions(read('src-tauri', 'nsis', 'installer.nsi'))
  const defined = new Set([...bundlerStrings, ...lines.map((line) => line.match(/^LangString (\w+) /)?.[1]).filter(Boolean)])
  const used = new Set(lines.flatMap((line) => [...line.matchAll(/\$\((\w+)\)/g)].map(([, name]) => name)))
  assert.ok(used.has('chooseHowToInstall') && used.size > 10, 'the texts were not found, so this contract read nothing')
  assert.deepEqual([...used].filter((name) => !defined.has(name)), [], 'the installer shows a text that nothing defines, so it appears blank')
})
