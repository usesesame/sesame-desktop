; Sesame-owned NSIS installer template.
;
; Derived from the Tauri 2.11.4 stock template (@tauri-apps/cli 2.11.4):
; https://raw.githubusercontent.com/tauri-apps/tauri/tauri-v2.11.4/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi
; Retrieved and pinned 2026-08-11 for `INS-001`.
; Refreshed against the Tauri 2.12.1 stock template (bundler 2.10.1): the
; Restart Manager include.
;
; Sesame's changes from upstream (search this file for "SESAME:" to find all
; of them):
;
;   1. The stock "Delete app data" uninstall checkbox and both
;      `RmDir /r "$APPDATA|$LOCALAPPDATA\${BUNDLEID}"` branches are removed.
;      That checkbox could recursively delete the entire bundle-ID data root,
;      including the active vault and its managed backups, from an ordinary
;      uninstall.
;   2. The WebView2 bootstrapper path is quoted before it is passed to
;      ExecWait. Upstream leaves it unquoted, which lets CreateProcess resolve
;      a $TEMP path containing a space to an earlier truncation of itself.
;   3. Silent same-version maintenance proceeds in place instead of treating
;      the unset custom-page radio state as an instruction to uninstall first.
;   4. A downgrade is refused before uninstall or copy in both interactive and
;      silent modes; silent refusal exits with code 3.
;   5. Sesame selects Tauri's `perMachine` install mode. The template's
;      existing branch therefore requires elevation and installs under Program
;      Files, instead of placing executable code under the current user's
;      writable LocalAppData directory.
;   6. The uninstaller removes the cli folder from the system Path right after
;      the running app check, while cli\sesame.exe still exists to do it, and
;      unregisters the browser native host only after that, so an uninstall
;      that stops on the Path leaves the browser integration working.
;   7. SESAME_CLOSE_RUNNING_APP replaces CheckIfAppIsRunning. Upstream closes
;      every program that has the main executable open, whatever it is, with
;      administrator rights. Sesame closes only processes that run from that
;      exact file and waits, for a bounded time, until the file can be
;      replaced or removed. If it still can't, an install stops before it
;      copies anything and an uninstall before it removes anything. A failed
;      copy of that file stops the install too. The uninstaller retries each
;      program file it removes for a bounded time, and if one is still there
;      it exits 2 and keeps uninstall.exe and the uninstall and install
;      location keys so the uninstall can run again.
;   8. An installer or uninstaller that runs with administrator rights keeps
;      its plugins and the WebView2 bootstrapper in a folder under Program
;      Files, which only administrators can write. Upstream uses $TEMP, where
;      a program running as the user can swap a file before it runs.
;   9. The installer reads the path of the Edge updater only from HKLM.
;      Upstream falls back to HKCU, which any program running as the user can
;      point at its own executable.
;  10. The build refuses the downloadBootstrapper mode, because nothing checks
;      the downloaded file before it runs.
;  11. An uninstall started from Windows Settings never runs from $TEMP.
;      Without `_?=` NSIS copies the uninstaller there and runs the copy with
;      administrator rights. The registered command passes `_?=` and
;      `/WINDOWS`, and the uninstaller then starts its own copy from a new
;      folder under Program Files, which Windows removes at the next restart.
;      Deployment tools often add /S to the end of the registered command,
;      after `_?=`, so the options are read from the whole command line.
;
; Everything else in this file is kept intentionally equivalent to upstream
; (updater handling, WebView2 install, shortcuts, signing) so a
; future Tauri CLI upgrade can be diffed cleanly against a fresh copy of the
; upstream template before this file is refreshed. Do not add other
; divergences here without updating that plan and its static contracts in
; tools/.
;
; Upstream copyright and license: Tauri Programme within The Commons
; Conservancy, MIT OR Apache-2.0. This derived file carries the same terms
; for its unmodified portions; see the Tauri repository for full license text.

Unicode true
ManifestDPIAware true
; Add in `dpiAwareness` `PerMonitorV2` to manifest for Windows 10 1607+ (note this should not affect lower versions since they should be able to ignore this and pick up `dpiAware` `true` set by `ManifestDPIAware true`)
; Currently undocumented on NSIS's website but is in the Docs folder of source tree, see
; https://github.com/kichik/nsis/blob/5fc0b87b819a9eec006df4967d08e522ddd651c9/Docs/src/attributes.but#L286-L300
; https://github.com/tauri-apps/tauri/pull/10106
ManifestDPIAwareness PerMonitorV2

!if "{{compression}}" == "none"
  SetCompress off
!else
  ; Set the compression algorithm. We default to LZMA.
  SetCompressor /SOLID "{{compression}}"
!endif

; Keep above !include to stay ahead of any plugin command
; see https://github.com/tauri-apps/tauri/pull/15422#discussion_r3289239624
{{#if signed_plugins_path}}
!addplugindir "{{signed_plugins_path}}"
{{/if}}

!include MUI2.nsh
!include FileFunc.nsh
!include x64.nsh
!include WordFunc.nsh
!include "utils.nsh"
!include "FileAssociation.nsh"
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
!include "Win\RestartManager.nsh"
!include "StrFunc.nsh"
${StrCase}
${StrLoc}

{{#if installer_hooks}}
!include "{{installer_hooks}}"
{{/if}}

!define WEBVIEW2APPGUID "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

!define MANUFACTURER "{{manufacturer}}"
!define PRODUCTNAME "{{product_name}}"
!define VERSION "{{version}}"
!define VERSIONWITHBUILD "{{version_with_build}}"
!define HOMEPAGE "{{homepage}}"
!define INSTALLMODE "{{install_mode}}"
!define LICENSE "{{license}}"
!define INSTALLERICON "{{installer_icon}}"
!define SIDEBARIMAGE "{{sidebar_image}}"
!define HEADERIMAGE "{{header_image}}"
!define UNINSTALLERICON "{{uninstaller_icon}}"
!define UNINSTALLERHEADERIMAGE "{{uninstaller_header_image}}"
!define MAINBINARYNAME "{{main_binary_name}}"
!define MAINBINARYSRCPATH "{{main_binary_path}}"
!define BUNDLEID "{{bundle_id}}"
!define COPYRIGHT "{{copyright}}"
!define OUTFILE "{{out_file}}"
!define ARCH "{{arch}}"
!define ADDITIONALPLUGINSPATH "{{additional_plugins_path}}"
!define ALLOWDOWNGRADES "{{allow_downgrades}}"
!define DISPLAYLANGUAGESELECTOR "{{display_language_selector}}"
!define INSTALLWEBVIEW2MODE "{{install_webview2_mode}}"
!define WEBVIEW2INSTALLERARGS "{{webview2_installer_args}}"
!define WEBVIEW2BOOTSTRAPPERPATH "{{webview2_bootstrapper_path}}"
!define WEBVIEW2INSTALLERPATH "{{webview2_installer_path}}"
!define MINIMUMWEBVIEW2VERSION "{{minimum_webview2_version}}"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
!define MANUPRODUCTKEY "${MANUKEY}\${PRODUCTNAME}"
!define UNINSTALLERSIGNCOMMAND "{{uninstaller_sign_cmd}}"
!define ESTIMATEDSIZE "{{estimated_size}}"
!define STARTMENUFOLDER "{{start_menu_folder}}"

Var PassiveMode
Var UpdateMode
Var NoShortcutMode
Var WixMode
Var OldMainBinaryName
Var SesameProgramLeft
Var ExistingVersionKind
Var Webview2InstallExitCode

; SESAME: change 8.
!macro SESAME_USE_PROTECTED_PLUGINS_FOLDER
  !if "${INSTALLMODE}" == "perMachine"
    UnsafeStrCpy $TEMP "$PROGRAMFILES64"
  !endif
  InitPluginsDir
!macroend

; SESAME: change 11.
!macro SESAME_LEAVE_INSTALL_FOLDER_TO_UNINSTALL
  !if "${INSTALLMODE}" == "perMachine"
    System::Call 'kernel32::GetCommandLine() t .r0'
    ${GetOptions} $0 "/WINDOWS" $1
    ${IfNot} ${Errors}
      StrCpy $2 ""
      ${GetOptions} $0 "/S" $1
      ${IfNot} ${Errors}
        StrCpy $2 "$2 /S"
      ${EndIf}
      ${GetOptions} $0 "/P" $1
      ${IfNot} ${Errors}
        StrCpy $2 "$2 /P"
      ${EndIf}
      ${GetOptions} $0 "/UPDATE" $1
      ${IfNot} ${Errors}
        StrCpy $2 "$2 /UPDATE"
      ${EndIf}
      System::Call 'kernel32::GetTickCount() i .r0'
      StrCpy $3 "$PROGRAMFILES64\${PRODUCTNAME}-uninstall-$0"
      SetErrorLevel 2
      ClearErrors
      CreateDirectory "$3"
      ${IfNot} ${Errors}
        System::Call 'kernel32::CopyFile(t "$EXEPATH", t "$3\uninstall-copy.exe", i 1) i .r0'
        System::Call 'kernel32::MoveFileEx(t "$3\uninstall-copy.exe", p 0, i 4)'
        System::Call 'kernel32::MoveFileEx(t "$3", p 0, i 4)'
        ${If} $0 <> 0
          SetOutPath "$PROGRAMFILES64"
          ClearErrors
          Exec '"$3\uninstall-copy.exe"$2 _?=$EXEDIR'
          ${IfNot} ${Errors}
            SetErrorLevel 0
            Quit
          ${EndIf}
        ${EndIf}
      ${EndIf}
      MessageBox MB_ICONEXCLAMATION "$(unableToUninstall)" /SD IDOK
      Quit
    ${EndIf}
  !endif
!macroend

!macro SESAME_REMOVE_UNINSTALLER
  ${If} $EXEFILE == "uninstall.exe"
    Delete "$INSTDIR\uninstall.exe"
  ${Else}
    !insertmacro SESAME_REMOVE_PROGRAM_FILE "$INSTDIR\uninstall.exe"
  ${EndIf}
!macroend

; SESAME: change 7.
!define /ifndef ERROR_MORE_DATA 234

!macro SESAME_RESOLVE_PATH path
  Push ${path}
  StrCpy ${path} ""
  System::Call 'kernel32::CreateFileW(w s, i 0, i 7, p 0, i 3, i 0, p 0) p .r0'
  ${If} $0 P<> -1
    System::Call 'kernel32::GetFinalPathNameByHandleW(p r0, w .s, i ${NSIS_MAX_STRLEN}, i 0) i .r1'
    Pop ${path}
    ${If} $1 = 0
    ${OrIf} $1 >= ${NSIS_MAX_STRLEN}
      StrCpy ${path} ""
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
!macroend

!macro SESAME_CHECK_REMOVABLE path
  Push "${path}"
  StrCpy $1 0
  System::Call 'kernel32::CreateFileW(w s, i 0x10000, i 7, p 0, i 3, i 0, p 0) p .r0'
  ${If} $0 P<> -1
    System::Call 'kernel32::SetFileInformationByHandle(p r0, i 21, *i 3, i 4) i .r1'
    ${If} $1 <> 0
      System::Call 'kernel32::SetFileInformationByHandle(p r0, i 21, *i 0, i 4)'
    ${Else}
      System::Call 'kernel32::SetFileInformationByHandle(p r0, i 4, *i 1, i 4) i .r1'
      System::Call 'kernel32::SetFileInformationByHandle(p r0, i 4, *i 0, i 4)'
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
!macroend

!macro SESAME_FIND_RUNNING_APP executablePath
  StrCpy $5 0
  StrCpy $R2 0
  StrCpy $R1 "${executablePath}"
  !insertmacro SESAME_RESOLVE_PATH $R1
  !insertmacro RestartManager_StartSession $R0
  ${If} $R0 != ""
    !insertmacro RestartManager_RegisterFile $R0 "${executablePath}"
    ${If} $0 = 0
      System::Call 'RSTRTMGR::RmGetList(i $R0, *i 0 r1, *i 0 r2, p 0, *i 0 r3) i .r0'
      ${If} $0 = ${ERROR_MORE_DATA}
        IntOp $2 $1 + 16
        IntOp $4 $2 * 668
        System::Alloc $4
        Pop $4
        IntOp $R2 $2 * ${SYSSIZEOF_RM_UNIQUE_PROCESS}
        System::Alloc $R2
        Pop $R2
        System::Call 'RSTRTMGR::RmGetList(i $R0, *i 0 r1, *i r2 r2, p r4, *i 0 r3) i .r0'
        ${If} $0 = 0
        ${AndIf} $2 > 0
          ${For} $3 1 $2
            IntOp $1 $3 - 1
            IntOp $1 $1 * 668
            ${IntPtrOp} $1 $4 + $1
            System::Call '*$1(i .r7, i .r8, i .r9)'
            StrCpy $R3 ""
            System::Call 'kernel32::OpenProcess(i 0x1000, i 0, i r7) p .r0'
            ${If} $0 P<> 0
              System::Call 'kernel32::QueryFullProcessImageNameW(p r0, i 0, w .R3, *i ${NSIS_MAX_STRLEN}) i .r1'
              ${If} $1 = 0
                StrCpy $R3 ""
              ${EndIf}
              System::Call 'kernel32::CloseHandle(p r0)'
              !insertmacro SESAME_RESOLVE_PATH $R3
            ${EndIf}
            ${If} $R1 != ""
            ${AndIf} $R3 == $R1
              IntOp $1 $5 * ${SYSSIZEOF_RM_UNIQUE_PROCESS}
              ${IntPtrOp} $1 $R2 + $1
              System::Call '*$1(i r7, i r8, i r9)'
              IntOp $5 $5 + 1
            ${EndIf}
          ${Next}
        ${EndIf}
        System::Free $4
      ${EndIf}
    ${EndIf}
    !insertmacro RestartManager_EndSession $R0
  ${EndIf}
!macroend

!macro SESAME_CLOSE_RUNNING_APP executablePath action
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  Push $R4
  StrCpy $R4 ""
  StrCpy $6 0
  ${If} ${FileExists} "${executablePath}"
    SetFileAttributes "${executablePath}" NORMAL
    ClearErrors
  ${EndIf}
  ${Do}
    !insertmacro SESAME_FIND_RUNNING_APP "${executablePath}"
    ${If} $5 > 0
      ${If} $R4 == ""
      ${AndIfNot} ${Silent}
      ${AndIf} $PassiveMode <> 1
        MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "Sesame is open. Choose OK to close it and continue." /SD IDOK IDOK sesame_close_running_app
        System::Free $R2
        Abort "Sesame is open, so nothing was changed."
        sesame_close_running_app:
      ${EndIf}
      StrCpy $R4 "asked"
      !insertmacro RestartManager_StartSession $R0
      ${If} $R0 != ""
        System::Call 'RSTRTMGR::RmRegisterResources(i $R0, i 0, p 0, i r5, p R2, i 0, p 0) i .r0'
        ${If} $0 = 0
          System::Call 'RSTRTMGR::RmShutdown(i $R0, i ${RmForceShutdown}, p 0) i .r0'
        ${EndIf}
        !insertmacro RestartManager_EndSession $R0
      ${EndIf}
      IntOp $6 $6 + 19
    ${EndIf}
    ${If} $R2 P<> 0
      System::Free $R2
    ${EndIf}
    ${If} $5 = 0
      ${IfNot} ${FileExists} "${executablePath}"
        ${ExitDo}
      ${EndIf}
      !if "${action}" == "replace"
        ClearErrors
        FileOpen $0 "${executablePath}" a
        ${IfNot} ${Errors}
          FileClose $0
          ${ExitDo}
        ${EndIf}
        ClearErrors
      !else
        !insertmacro SESAME_CHECK_REMOVABLE "${executablePath}"
        ${If} $1 <> 0
          ${ExitDo}
        ${EndIf}
      !endif
    ${EndIf}
    IntOp $6 $6 + 1
    ${If} $6 >= 100
      ${If} $5 > 0
        Abort "Sesame is still open, so nothing was changed. Close it and try again."
      ${EndIf}
      Abort "Sesame's files are still in use, so nothing was changed. Close Sesame and your other programs or restart the computer, then try again."
    ${EndIf}
    Sleep 100
  ${Loop}
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
!macroend

!macro SESAME_REMOVE_PROGRAM_FILE path
  Push $0
  StrCpy $0 0
  ${Do}
    Delete "${path}"
    ${IfNot} ${FileExists} "${path}"
      ${ExitDo}
    ${EndIf}
    IntOp $0 $0 + 1
    ${If} $0 >= 100
      StrCpy $SesameProgramLeft 1
      DetailPrint "Sesame could not remove ${path} because another program still has it open."
      ${ExitDo}
    ${EndIf}
    Sleep 100
  ${Loop}
  Pop $0
!macroend

Name "${PRODUCTNAME}"
BrandingText "${COPYRIGHT}"
OutFile "${OUTFILE}"

; We don't actually use this value as default install path,
; it's just for nsis to append the product name folder in the directory selector
; https://nsis.sourceforge.io/Reference/InstallDir
!define PLACEHOLDER_INSTALL_DIR "placeholder\${PRODUCTNAME}"
InstallDir "${PLACEHOLDER_INSTALL_DIR}"

VIProductVersion "${VERSIONWITHBUILD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME}"
VIAddVersionKey "LegalCopyright" "${COPYRIGHT}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

# additional plugins
!addplugindir "${ADDITIONALPLUGINSPATH}"

; Uninstaller signing command
!if "${UNINSTALLERSIGNCOMMAND}" != ""
  !uninstfinalize '${UNINSTALLERSIGNCOMMAND}'
!endif

; Handle install mode, `perUser`, `perMachine` or `both`
!if "${INSTALLMODE}" == "perMachine"
  RequestExecutionLevel admin
!endif

!if "${INSTALLMODE}" == "currentUser"
  RequestExecutionLevel user
!endif

!if "${INSTALLMODE}" == "both"
  !define MULTIUSER_MUI
  !define MULTIUSER_INSTALLMODE_INSTDIR "${PRODUCTNAME}"
  !define MULTIUSER_INSTALLMODE_COMMANDLINE
  !if "${ARCH}" == "x64"
    !define MULTIUSER_USE_PROGRAMFILES64
  !else if "${ARCH}" == "arm64"
    !define MULTIUSER_USE_PROGRAMFILES64
  !endif
  !define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_KEY "${UNINSTKEY}"
  !define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_VALUENAME "CurrentUser"
  !define MULTIUSER_INSTALLMODEPAGE_SHOWUSERNAME
  !define MULTIUSER_EXECUTIONLEVEL Highest
  !include MultiUser.nsh
!endif

; Installer icon
!if "${INSTALLERICON}" != ""
  !define MUI_ICON "${INSTALLERICON}"
!endif

; Installer sidebar image
!if "${SIDEBARIMAGE}" != ""
  !define MUI_WELCOMEFINISHPAGE_BITMAP "${SIDEBARIMAGE}"
!endif

; Enable header images for installer and uninstaller pages when either image is configured.
!if "${HEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE
!else if "${UNINSTALLERHEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE
!endif

; Installer header image
!if "${HEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE_BITMAP "${HEADERIMAGE}"
!endif

; Uninstaller header image
!if "${UNINSTALLERHEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE_UNBITMAP "${UNINSTALLERHEADERIMAGE}"
!endif

; Uninstaller icon
!if "${UNINSTALLERICON}" != ""
  !define MUI_UNICON "${UNINSTALLERICON}"
!endif

; Define registry key to store installer language
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "${MANUPRODUCTKEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "Installer Language"

; Installer pages, must be ordered as they appear
; 1. Welcome Page
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME

; 2. License Page (if defined)
!if "${LICENSE}" != ""
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !insertmacro MUI_PAGE_LICENSE "${LICENSE}"
!endif

; 3. Install mode (if it is set to `both`)
!if "${INSTALLMODE}" == "both"
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !insertmacro MULTIUSER_PAGE_INSTALLMODE
!endif

; 4. Custom page to ask user if he wants to reinstall/uninstall
;    only if a previous installation was detected
Var ReinstallPageCheck
Page custom PageReinstall PageLeaveReinstall
Function PageReinstall
  ; Uninstall previous WiX installation if exists.
  ;
  ; A WiX installer stores the installation info in registry
  ; using a UUID and so we have to loop through all keys under
  ; `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall`
  ; and check if `DisplayName` and `Publisher` keys match ${PRODUCTNAME} and ${MANUFACTURER}
  ;
  ; This has a potential issue that there maybe another installation that matches
  ; our ${PRODUCTNAME} and ${MANUFACTURER} but wasn't installed by our WiX installer,
  ; however, this should be fine since the user will have to confirm the uninstallation
  ; and they can chose to abort it if doesn't make sense.
  StrCpy $0 0
  wix_loop:
    EnumRegKey $1 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall" $0
    StrCmp $1 "" wix_loop_done ; Exit loop if there is no more keys to loop on
    IntOp $0 $0 + 1
    ReadRegStr $R0 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "DisplayName"
    ReadRegStr $R1 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "Publisher"
    StrCmp "$R0$R1" "${PRODUCTNAME}${MANUFACTURER}" 0 wix_loop
    ReadRegStr $R0 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "UninstallString"
    ${StrCase} $R1 $R0 "L"
    ${StrLoc} $R0 $R1 "msiexec" ">"
    StrCmp $R0 0 0 wix_loop_done
    StrCpy $WixMode 1
    StrCpy $R6 "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1"
    Goto compare_version
  wix_loop_done:

  ; Check if there is an existing installation, if not, abort the reinstall page
  ReadRegStr $R0 SHCTX "${UNINSTKEY}" ""
  ReadRegStr $R1 SHCTX "${UNINSTKEY}" "UninstallString"
  ${IfThen} "$R0$R1" == "" ${|} Abort ${|}

  ; Compare this installar version with the existing installation
  ; and modify the messages presented to the user accordingly
  compare_version:
  StrCpy $ExistingVersionKind "$(older)"
  ${If} $WixMode = 1
    ReadRegStr $R0 HKLM "$R6" "DisplayVersion"
  ${Else}
    ReadRegStr $R0 SHCTX "${UNINSTKEY}" "DisplayVersion"
  ${EndIf}
  ${IfThen} $R0 == "" ${|} StrCpy $ExistingVersionKind "$(unknown)" ${|}

  nsis_tauri_utils::SemverCompare "${VERSION}" $R0
  Pop $R0
  ; Reinstalling the same version
  ${If} $R0 = 0
    StrCpy $R1 "$(alreadyInstalledLong)"
    StrCpy $R2 "$(addOrReinstall)"
    StrCpy $R3 "$(uninstallApp)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseMaintenanceOption)"
  ; Upgrading
  ${ElseIf} $R0 = 1
    StrCpy $R1 "$(olderOrUnknownVersionInstalled)"
    StrCpy $R2 "$(uninstallBeforeInstalling)"
    StrCpy $R3 "$(dontUninstall)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseHowToInstall)"
  ; Downgrading
  ${ElseIf} $R0 = -1
    StrCpy $R1 "$(newerVersionInstalled)"
    !if "${ALLOWDOWNGRADES}" == "true"
      StrCpy $R2 "$(uninstallBeforeInstalling)"
      StrCpy $R3 "$(dontUninstall)"
    !else
      ; SESAME: REL-003 requires an older package to refuse the transition,
      ; not offer to uninstall the newer application and continue. Tauri's
      ; stock template disables only one radio button, so an interactive user
      ; can still remove the newer installation and install the older one.
      ; Silent mode is rejected again in EarlyChecks as defense in depth.
      ${IfNot} ${Silent}
        MessageBox MB_ICONSTOP|MB_OK "$(newerVersionInstalled)$\r$\n$(dontUninstallDowngrade)"
      ${EndIf}
      SetErrorLevel 3
      Quit
    !endif
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseHowToInstall)"
  ${Else}
    Abort
  ${EndIf}

  ; Skip showing the page if passive
  ;
  ; Note that we don't call this earlier at the begining
  ; of this function because we need to populate some variables
  ; related to current installed version if detected and whether
  ; we are downgrading or not.
  ${If} $PassiveMode = 1
    Call PageLeaveReinstall
  ${Else}
    nsDialogs::Create 1018
    Pop $R4
    ${IfThen} $(^RTL) = 1 ${|} nsDialogs::SetRTL $(^RTL) ${|}

    ${NSD_CreateLabel} 0 0 100% 24u $R1
    Pop $R1

    ${NSD_CreateRadioButton} 30u 50u -30u 8u $R2
    Pop $R2
    ${NSD_OnClick} $R2 PageReinstallUpdateSelection

    ${NSD_CreateRadioButton} 30u 70u -30u 8u $R3
    Pop $R3
    ; Disable this radio button if downgrading and downgrades are disabled
    !if "${ALLOWDOWNGRADES}" == "false"
      ${IfThen} $R0 = -1 ${|} EnableWindow $R3 0 ${|}
    !endif
    ${NSD_OnClick} $R3 PageReinstallUpdateSelection

    ; Check the first radio button if this the first time
    ; we enter this page or if the second button wasn't
    ; selected the last time we were on this page
    ${If} $ReinstallPageCheck <> 2
      SendMessage $R2 ${BM_SETCHECK} ${BST_CHECKED} 0
    ${Else}
      SendMessage $R3 ${BM_SETCHECK} ${BST_CHECKED} 0
    ${EndIf}

    ${NSD_SetFocus} $R2
    nsDialogs::Show
  ${EndIf}
FunctionEnd
Function PageReinstallUpdateSelection
  ${NSD_GetState} $R2 $R1
  ${If} $R1 == ${BST_CHECKED}
    StrCpy $ReinstallPageCheck 1
  ${Else}
    StrCpy $ReinstallPageCheck 2
  ${EndIf}
FunctionEnd
Function PageLeaveReinstall
  ${NSD_GetState} $R2 $R1

  ; If migrating from Wix, always uninstall
  ${If} $WixMode = 1
    Goto reinst_uninstall
  ${EndIf}

  ; In update mode, always proceeds without uninstalling
  ${If} $UpdateMode = 1
    Goto reinst_done
  ${EndIf}

  ; SESAME: the stock silent same-version path reaches this callback without a
  ; selected radio button, interprets that empty state as "uninstall", and
  ; launches the old uninstaller before copying the replacement. The REL-003
  ; VM reproduced two truncated executables and exit code 2 through that path;
  ; the identical installer with /UPDATE succeeded. Silent same-version
  ; maintenance is an in-place reinstall, matching the interactive default.
  ${If} ${Silent}
  ${AndIf} $R0 = 0
    Goto reinst_done
  ${EndIf}

  ; $R0 holds whether same(0)/upgrading(1)/downgrading(-1) version
  ; $R1 holds the radio buttons state:
  ;   1 => first choice was selected
  ;   0 => second choice was selected
  ${If} $R0 = 0 ; Same version, proceed
    ${If} $R1 = 1              ; User chose to add/reinstall
      Goto reinst_done
    ${Else}                    ; User chose to uninstall
      Goto reinst_uninstall
    ${EndIf}
  ${ElseIf} $R0 = 1 ; Upgrading
    ${If} $R1 = 1              ; User chose to uninstall
      Goto reinst_uninstall
    ${Else}
      Goto reinst_done         ; User chose NOT to uninstall
    ${EndIf}
  ${ElseIf} $R0 = -1 ; Downgrading
    ${If} $R1 = 1              ; User chose to uninstall
      Goto reinst_uninstall
    ${Else}
      Goto reinst_done         ; User chose NOT to uninstall
    ${EndIf}
  ${EndIf}

  reinst_uninstall:
    HideWindow
    ClearErrors

    ${If} $WixMode = 1
      ReadRegStr $R1 HKLM "$R6" "UninstallString"
      ExecWait '$R1' $0
    ${Else}
      ReadRegStr $4 SHCTX "${MANUPRODUCTKEY}" ""
      StrCpy $R5 ""
      ClearErrors
      GetFullPathName $R5 "$4"

      StrCpy $R2 0
      StrLen $R0 "$PROGRAMFILES64"
      IntOp $R0 $R0 + 1
      StrCpy $R3 $R5 $R0
      ${If} $R3 == "$PROGRAMFILES64\"
        StrCpy $R2 1
      ${EndIf}
      StrLen $R0 "$PROGRAMFILES"
      IntOp $R0 $R0 + 1
      StrCpy $R3 $R5 $R0
      ${If} $R3 == "$PROGRAMFILES\"
        StrCpy $R2 1
      ${EndIf}

      ${If} $R2 = 1
        StrCpy $R1 '"$R5\uninstall.exe"'
        ${IfThen} $UpdateMode = 1 ${|} StrCpy $R1 "$R1 /UPDATE" ${|} ; append /UPDATE
        ${IfThen} $PassiveMode = 1 ${|} StrCpy $R1 "$R1 /P" ${|} ; append /P
        StrCpy $R1 "$R1 _?=$R5" ; append uninstall directory
        ClearErrors
        ExecWait '$R1' $0

        ${If} $0 = 0
        ${AndIfNot} ${Errors}
        ${AndIf} $R5 != $INSTDIR
          Delete "$R5\uninstall.exe"
          RMDir "$R5"
          ClearErrors
        ${EndIf}
      ${Else}
        StrCpy $0 0
        ClearErrors
      ${EndIf}
    ${EndIf}

    BringToFront

    ${IfThen} ${Errors} ${|} StrCpy $0 2 ${|} ; ExecWait failed, set fake exit code

    ${If} $0 <> 0
    ${OrIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
      ; User cancelled wix uninstaller? return to select un/reinstall page
      ${If} $WixMode = 1
      ${AndIf} $0 = 1602
        Abort
      ${EndIf}

      ; User cancelled NSIS uninstaller? return to select un/reinstall page
      ${If} $0 = 1
        Abort
      ${EndIf}

      ; Other erros? show generic error message and return to select un/reinstall page
      MessageBox MB_ICONEXCLAMATION "$(unableToUninstall)"
      Abort
    ${EndIf}
  reinst_done:
FunctionEnd

; 6. Start menu shortcut page
Var AppStartMenuFolder
!if "${STARTMENUFOLDER}" != ""
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !define MUI_STARTMENUPAGE_DEFAULTFOLDER "${STARTMENUFOLDER}"
!else
  !define MUI_PAGE_CUSTOMFUNCTION_PRE Skip
!endif
!insertmacro MUI_PAGE_STARTMENU Application $AppStartMenuFolder

; 7. Installation page
!insertmacro MUI_PAGE_INSTFILES

; 8. Finish page
;
; Don't auto jump to finish page after installation page,
; because the installation page has useful info that can be used debug any issues with the installer.
!define MUI_FINISHPAGE_NOAUTOCLOSE
; Use show readme button in the finish page as a button create a desktop shortcut
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(createDesktop)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateOrUpdateDesktopShortcut
; Show run app after installation.
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION RunMainBinary
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_FINISH

Function RunMainBinary
  nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
FunctionEnd

; Uninstaller Pages
; 1. Confirm uninstall page
;
; SESAME: upstream Tauri puts a "Delete app data" checkbox on this page that,
; if checked, recursively deletes the entire bundle-ID data root -- including
; the vault and its managed backups -- during an ordinary uninstall. Sesame
; never offers that as an uninstall action. The checkbox, its backing
; variables, and the leave-handler that read its state are removed outright
; rather than merely left unchecked by default; see the matching removal in
; the Uninstall section below. In its
; place this shows a plain notice that the vault and backups are preserved.
!define /ifndef WS_EX_LAYOUTRTL         0x00400000
!define /ifndef WS_CHILD                0x40000000
!define /ifndef WS_VISIBLE              0x10000000
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ConfirmShow
Function un.ConfirmShow ; Show a plain data-preservation notice
  ; $1 inner dialog HWND
  ; $2 window DPI
  ; $3 style
  ; $4 x
  ; $5 y
  ; $6 width
  ; $7 height
  FindWindow $1 "#32770" "" $HWNDPARENT ; Find inner dialog
  System::Call "user32::GetDpiForWindow(p r1) i .r2"
  ${If} $(^RTL) = 1
    StrCpy $3 "${WS_EX_LAYOUTRTL}"
    IntOp $4 50 * $2
  ${Else}
    StrCpy $3 "0"
    IntOp $4 0 * $2
  ${EndIf}
  IntOp $5 100 * $2
  IntOp $6 400 * $2
  IntOp $7 44 * $2
  IntOp $4 $4 / 96
  IntOp $5 $5 / 96
  IntOp $6 $6 / 96
  IntOp $7 $7 / 96
  System::Call 'user32::CreateWindowEx(i r3, w "STATIC", w "Your vault and backups are preserved. Delete them only from inside Sesame.", i ${WS_CHILD}|${WS_VISIBLE}, i r4, i r5, i r6, i r7, p r1, i0, i0, i0) i .s'
  Pop $0
  SendMessage $HWNDPARENT ${WM_GETFONT} 0 0 $1
  SendMessage $0 ${WM_SETFONT} $1 1
FunctionEnd
!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipIfPassive
!insertmacro MUI_UNPAGE_CONFIRM

; 2. Uninstalling Page
!insertmacro MUI_UNPAGE_INSTFILES

;Languages
{{#each languages}}
!insertmacro MUI_LANGUAGE "{{this}}"
{{/each}}
!insertmacro MUI_RESERVEFILE_LANGDLL
{{#each language_files}}
  !include "{{this}}"
{{/each}}

Function .onInit
  !insertmacro SESAME_USE_PROTECTED_PLUGINS_FOLDER

  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/NS" $NoShortcutMode
  ${IfNot} ${Errors}
    StrCpy $NoShortcutMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}

  !if "${DISPLAYLANGUAGESELECTOR}" == "true"
    !insertmacro MUI_LANGDLL_DISPLAY
  !endif

  !insertmacro SetContext

  !if "${INSTALLMODE}" == "perMachine"
    StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCTNAME}"
  !else if "${INSTALLMODE}" == "currentUser"
    StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"
  !endif


  !if "${INSTALLMODE}" == "both"
    !insertmacro MULTIUSER_INIT
  !endif
FunctionEnd


Section EarlyChecks
  ; Abort silent installer if downgrades is disabled
  !if "${ALLOWDOWNGRADES}" == "false"
  ${If} ${Silent}
    ; If downgrading
    ${If} $R0 = -1
      System::Call 'kernel32::AttachConsole(i -1)i.r0'
      ${If} $0 <> 0
        System::Call 'kernel32::GetStdHandle(i -11)i.r0'
        System::call 'kernel32::SetConsoleTextAttribute(i r0, i 0x0004)' ; set red color
        FileWrite $0 "$(silentDowngrades)"
      ${EndIf}
      SetErrorLevel 3
      Quit
    ${EndIf}
  ${EndIf}
  !endif

SectionEnd

Section WebView2
  ; Check if Webview2 is already installed and skip this section
  ${If} ${RunningX64}
    ReadRegStr $4 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${Else}
    ReadRegStr $4 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${EndIf}
  ${If} $4 == ""
    ReadRegStr $4 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${EndIf}

  ${If} $4 == ""
    ; Webview2 installation
    ;
    ; Skip if updating
    ${If} $UpdateMode <> 1
      !if "${INSTALLWEBVIEW2MODE}" == "downloadBootstrapper"
        !error "Sesame ships the WebView2 bootstrapper inside the installer. Nothing checks a downloaded one."
      !endif

      !if "${INSTALLWEBVIEW2MODE}" == "embedBootstrapper"
        File "/oname=$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" "${WEBVIEW2BOOTSTRAPPERPATH}"
        DetailPrint "$(installingWebview2)"
        StrCpy $6 "$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe"
        Goto install_webview2
      !endif

      !if "${INSTALLWEBVIEW2MODE}" == "offlineInstaller"
        File "/oname=$PLUGINSDIR\MicrosoftEdgeWebView2RuntimeInstaller.exe" "${WEBVIEW2INSTALLERPATH}"
        DetailPrint "$(installingWebview2)"
        StrCpy $6 "$PLUGINSDIR\MicrosoftEdgeWebView2RuntimeInstaller.exe"
        Goto install_webview2
      !endif

      Goto webview2_done

      install_webview2:
        DetailPrint "$(installingWebview2)"
        ; $6 holds the path to the webview2 installer
        ; SESAME: upstream Tauri interpolates $6 into the command line without
        ; quoting it. The path can contain a space (C:\Program Files\...),
        ; and CreateProcess resolves an unquoted path by trying each truncation
        ; at a space in turn, so "C:\Program.exe" would be launched ahead of
        ; the real bootstrapper. That is a local privilege escalation whenever
        ; this installer runs elevated and any such truncation is writable.
        ; Quoting the path removes the ambiguity.
        ExecWait '"$6" ${WEBVIEW2INSTALLERARGS} /install' $Webview2InstallExitCode
        ${If} $Webview2InstallExitCode = 0
          DetailPrint "$(webview2InstallSuccess)"
        ${Else}
          DetailPrint "$(webview2InstallError)"
          Abort "$(webview2AbortError)"
        ${EndIf}
      webview2_done:
    ${EndIf}
  ${Else}
    !if "${MINIMUMWEBVIEW2VERSION}" != ""
      ${VersionCompare} "${MINIMUMWEBVIEW2VERSION}" "$4" $R0
      ${If} $R0 = 1
        update_webview:
          DetailPrint "$(installingWebview2)"
          ${If} ${RunningX64}
            ReadRegStr $R1 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate" "path"
          ${Else}
            ReadRegStr $R1 HKLM "SOFTWARE\Microsoft\EdgeUpdate" "path"
          ${EndIf}
          ${If} $R1 != ""
            ; Chromium updater docs: https://source.chromium.org/chromium/chromium/src/+/main:docs/updater/user_manual.md
            ; Modified from "HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft EdgeWebView\ModifyPath"
            ExecWait `"$R1" /install appguid=${WEBVIEW2APPGUID}&needsadmin=true` $Webview2InstallExitCode
            ${If} $Webview2InstallExitCode = 0
              DetailPrint "$(webview2InstallSuccess)"
            ${Else}
              MessageBox MB_ICONEXCLAMATION|MB_ABORTRETRYIGNORE "$(webview2InstallError)" IDIGNORE ignore IDRETRY update_webview
              Quit
              ignore:
            ${EndIf}
          ${EndIf}
      ${EndIf}
    !endif
  ${EndIf}
SectionEnd

Section Install
  SetOutPath $INSTDIR

  !ifmacrodef NSIS_HOOK_PREINSTALL
    !insertmacro NSIS_HOOK_PREINSTALL
  !endif

  !insertmacro SESAME_CLOSE_RUNNING_APP "$INSTDIR\${MAINBINARYNAME}.exe" replace

  ; Copy main executable
  AllowSkipFiles off
  File "${MAINBINARYSRCPATH}"
  AllowSkipFiles on

  ; Copy resources
  {{#each resources_dirs}}
    CreateDirectory "$INSTDIR\\{{this}}"
  {{/each}}
  {{#each resources}}
    File /a "/oname={{this.[1]}}" "{{no-escape @key}}"
  {{/each}}

  ; Copy external binaries
  {{#each binaries}}
    File /a "/oname={{this}}" "{{no-escape @key}}"
  {{/each}}

  ; Create file associations
  {{#each file_associations as |association| ~}}
    {{#each association.ext as |ext| ~}}
       !insertmacro APP_ASSOCIATE "{{ext}}" "{{or association.name ext}}" "{{association-description association.description ext}}" "$INSTDIR\${MAINBINARYNAME}.exe,0" "Open with ${PRODUCTNAME}" "$INSTDIR\${MAINBINARYNAME}.exe $\"%1$\""
    {{/each}}
  {{/each}}

  ; Register deep links
  {{#each deep_link_protocols as |protocol| ~}}
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}" "URL Protocol" ""
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}" "" "URL:${BUNDLEID} protocol"
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  {{/each}}

  ; Create uninstaller
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Save $INSTDIR in registry for future installations
  WriteRegStr SHCTX "${MANUPRODUCTKEY}" "" $INSTDIR

  !if "${INSTALLMODE}" == "both"
    ; Save install mode to be selected by default for the next installation such as updating
    ; or when uninstalling
    WriteRegStr SHCTX "${UNINSTKEY}" $MultiUser.InstallMode 1
  !endif

  ; Remove old main binary if it doesn't match new main binary name
  ReadRegStr $OldMainBinaryName SHCTX "${UNINSTKEY}" "MainBinaryName"
  ${If} $OldMainBinaryName != ""
  ${AndIf} $OldMainBinaryName != "${MAINBINARYNAME}.exe"
    Delete "$INSTDIR\$OldMainBinaryName"
  ${EndIf}

  ; Save current MAINBINARYNAME for future updates
  WriteRegStr SHCTX "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"

  ; Registry information for add/remove programs
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr SHCTX "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr SHCTX "${UNINSTKEY}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr SHCTX "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\" /WINDOWS _?=$INSTDIR"
  WriteRegStr SHCTX "${UNINSTKEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /WINDOWS /S _?=$INSTDIR"
  WriteRegDWORD SHCTX "${UNINSTKEY}" "NoModify" "1"
  WriteRegDWORD SHCTX "${UNINSTKEY}" "NoRepair" "1"

  ${GetSize} "$INSTDIR" "/M=uninstall.exe /S=0K /G=0" $0 $1 $2
  IntOp $0 $0 + ${ESTIMATEDSIZE}
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD SHCTX "${UNINSTKEY}" "EstimatedSize" "$0"

  !if "${HOMEPAGE}" != ""
    WriteRegStr SHCTX "${UNINSTKEY}" "URLInfoAbout" "${HOMEPAGE}"
    WriteRegStr SHCTX "${UNINSTKEY}" "URLUpdateInfo" "${HOMEPAGE}"
    WriteRegStr SHCTX "${UNINSTKEY}" "HelpLink" "${HOMEPAGE}"
  !endif

  ; Create start menu shortcut
  !insertmacro MUI_STARTMENU_WRITE_BEGIN Application
    Call CreateOrUpdateStartMenuShortcut
  !insertmacro MUI_STARTMENU_WRITE_END

  ; Create desktop shortcut for silent and passive installers
  ; because finish page will be skipped
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Call CreateOrUpdateDesktopShortcut
  ${EndIf}

  !ifmacrodef NSIS_HOOK_POSTINSTALL
    !insertmacro NSIS_HOOK_POSTINSTALL
  !endif

  ; Auto close this page for passive mode
  ${If} $PassiveMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ; Check for `/R` flag only in silent and passive installers because
  ; GUI installer has a toggle for the user to (re)start the app
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${GetOptions} $CMDLINE "/R" $R0
    ${IfNot} ${Errors}
      ${GetOptions} $CMDLINE "/ARGS" $R0
      nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" "$R0"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro SESAME_USE_PROTECTED_PLUGINS_FOLDER

  !insertmacro SESAME_LEAVE_INSTALL_FOLDER_TO_UNINSTALL

  !insertmacro SetContext

  !if "${INSTALLMODE}" == "both"
    !insertmacro MULTIUSER_UNINIT
  !endif

  !insertmacro MUI_UNGETLANGUAGE

  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
FunctionEnd

Section Uninstall

  !ifmacrodef NSIS_HOOK_PREUNINSTALL
    !insertmacro NSIS_HOOK_PREUNINSTALL
  !endif

  !insertmacro SESAME_CLOSE_RUNNING_APP "$INSTDIR\${MAINBINARYNAME}.exe" remove

  ; SESAME: change 6.
  !insertmacro SESAME_REMOVE_TERMINAL_PATH
  !insertmacro SESAME_UNREGISTER_NATIVE_HOST

  ; Delete the app directory and its content from disk
  ; Copy main executable
  !insertmacro SESAME_REMOVE_PROGRAM_FILE "$INSTDIR\${MAINBINARYNAME}.exe"

  ; Delete resources
  {{#each resources}}
    !insertmacro SESAME_REMOVE_PROGRAM_FILE "$INSTDIR\\{{this.[1]}}"
  {{/each}}

  ; Delete external binaries
  {{#each binaries}}
    !insertmacro SESAME_REMOVE_PROGRAM_FILE "$INSTDIR\\{{this}}"
  {{/each}}

  ; Delete app associations
  {{#each file_associations as |association| ~}}
    {{#each association.ext as |ext| ~}}
      !insertmacro APP_UNASSOCIATE "{{ext}}" "{{or association.name ext}}"
    {{/each}}
  {{/each}}

  ; Delete deep links
  {{#each deep_link_protocols as |protocol| ~}}
    ReadRegStr $R7 SHCTX "Software\Classes\\{{protocol}}\shell\open\command" ""
    ${If} $R7 == "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
      DeleteRegKey SHCTX "Software\Classes\\{{protocol}}"
    ${EndIf}
  {{/each}}


  ; Delete uninstaller
  ${If} $SesameProgramLeft <> 1
    !insertmacro SESAME_REMOVE_UNINSTALLER
  ${EndIf}

  {{#each resources_ancestors}}
  RMDir /REBOOTOK "$INSTDIR\\{{this}}"
  {{/each}}
  RMDir "$INSTDIR"

  ; Remove shortcuts if not updating
  ${If} $UpdateMode <> 1
    !insertmacro DeleteAppUserModelId

    ; Remove start menu shortcut
    !insertmacro MUI_STARTMENU_GETFOLDER Application $AppStartMenuFolder
    !insertmacro IsShortcutTarget "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
      Delete "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
      RMDir "$SMPROGRAMS\$AppStartMenuFolder"
    ${EndIf}
    !insertmacro IsShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${EndIf}

    ; Remove desktop shortcuts
    !insertmacro IsShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$DESKTOP\${PRODUCTNAME}.lnk"
      Delete "$DESKTOP\${PRODUCTNAME}.lnk"
    ${EndIf}
  ${EndIf}

  ; Remove registry information for add/remove programs
  ${If} $SesameProgramLeft <> 1
    !if "${INSTALLMODE}" == "both"
      DeleteRegKey SHCTX "${UNINSTKEY}"
    !else if "${INSTALLMODE}" == "perMachine"
      DeleteRegKey HKLM "${UNINSTKEY}"
    !else
      DeleteRegKey HKCU "${UNINSTKEY}"
    !endif
  ${EndIf}

  ; Removes the Autostart entry for ${PRODUCTNAME} from the HKCU Run key if it exists.
  ; This ensures the program does not launch automatically after uninstallation if it exists.
  ; If it doesn't exist, it does nothing.
  ; We do this when not updating (to preserve the registry value on updates)
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
  ${EndIf}

  ; SESAME: upstream Tauri deletes the entire bundle-ID data root here
  ; ("RmDir /r $APPDATA\${BUNDLEID}" and the $LOCALAPPDATA equivalent) when
  ; the "Delete app data" checkbox from un.ConfirmShow above was checked.
  ; That checkbox no longer exists, and nothing in this uninstaller ever
  ; recursively removes $APPDATA\${BUNDLEID} or $LOCALAPPDATA\${BUNDLEID}.
  ; The vault, managed backups, recovery state, and every other file under
  ; the bundle-ID data root survive uninstall unconditionally; only
  ; Sesame's in-app "Delete local vault" action may remove them. Only the
  ; install-location bookkeeping registry keys are cleared below; none of
  ; them hold vault data.
  ${If} $UpdateMode <> 1
  ${AndIf} $SesameProgramLeft <> 1
    ; Clear the install location $INSTDIR from registry
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"

    ; Clear the install language from registry
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
  ${EndIf}

  !ifmacrodef NSIS_HOOK_POSTUNINSTALL
    !insertmacro NSIS_HOOK_POSTUNINSTALL
  !endif

  ${If} $SesameProgramLeft = 1
    SetErrorLevel 2
  ${EndIf}

  ; Auto close if passive mode or updating
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

Function Skip
  Abort
FunctionEnd

Function SkipIfPassive
  ${IfThen} $PassiveMode = 1  ${|} Abort ${|}
FunctionEnd
Function un.SkipIfPassive
  ${IfThen} $PassiveMode = 1  ${|} Abort ${|}
FunctionEnd

Function CreateOrUpdateStartMenuShortcut
  ; We used to use product name as MAINBINARYNAME
  ; migrate old shortcuts to target the new MAINBINARYNAME
  StrCpy $R0 0

  !insertmacro IsShortcutTarget "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\$OldMainBinaryName"
  Pop $0
  ${If} $0 = 1
    !insertmacro SetShortcutTarget "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $R0 1
  ${EndIf}

  !insertmacro IsShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\$OldMainBinaryName"
  Pop $0
  ${If} $0 = 1
    !insertmacro SetShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $R0 1
  ${EndIf}

  ${If} $R0 = 1
    Return
  ${EndIf}

  ; Skip creating shortcut if in update mode or no shortcut mode
  ; but always create if migrating from wix
  ${If} $WixMode = 0
    ${If} $UpdateMode = 1
    ${OrIf} $NoShortcutMode = 1
      Return
    ${EndIf}
  ${EndIf}

  !if "${STARTMENUFOLDER}" != ""
    CreateDirectory "$SMPROGRAMS\$AppStartMenuFolder"
    CreateShortcut "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
  !else
    CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  !endif
FunctionEnd

Function CreateOrUpdateDesktopShortcut
  ; We used to use product name as MAINBINARYNAME
  ; migrate old shortcuts to target the new MAINBINARYNAME
  !insertmacro IsShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\$OldMainBinaryName"
  Pop $0
  ${If} $0 = 1
    !insertmacro SetShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Return
  ${EndIf}

  ; Skip creating shortcut if in update mode or no shortcut mode
  ; but always create if migrating from wix
  ${If} $WixMode = 0
    ${If} $UpdateMode = 1
    ${OrIf} $NoShortcutMode = 1
      Return
    ${EndIf}
  ${EndIf}

  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
FunctionEnd
