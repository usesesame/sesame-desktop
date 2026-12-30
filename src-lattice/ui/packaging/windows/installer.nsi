Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "WordFunc.nsh"

!ifndef VERSION
  !define VERSION "0.10.0"
!endif
!ifndef OUTFILE
  !define OUTFILE "Sesame_${VERSION}_x64-setup.exe"
!endif
!ifndef BIN_DIR
  !define BIN_DIR "dist\windows-x64"
!endif

!define PRODUCT_NAME "Sesame"
!define BUNDLE_ID "app.usesesame.desktop"
!define INSTALL_MODE "perMachine"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}"

Name "${PRODUCT_NAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${PRODUCT_NAME}"
RequestExecutionLevel admin
SetCompressor /SOLID lzma

Var PassiveMode
Var UpdateMode
Var RelaunchMode
Var RelaunchArgs
Var InstalledVersion

Function SkipIfPassive
  ${If} $PassiveMode == "1"
    Abort
  ${EndIf}
FunctionEnd

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION RunMainBinaryAsUser
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function RunMainBinaryAsUser
  ShellExecAsUser::ShellExecAsUser "" "$INSTDIR\sesame.exe" "$RelaunchArgs"
FunctionEnd

Function .onInit
  UnsafeStrCpy $TEMP "$PROGRAMFILES64"
  InitPluginsDir
  SetShellVarContext all
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
  StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCT_NAME}"

  StrCpy $PassiveMode "0"
  StrCpy $UpdateMode "0"
  StrCpy $RelaunchMode "0"
  StrCpy $RelaunchArgs ""

  ${GetParameters} $0
  ${GetOptions} $0 "/P" $1
  ${IfNot} ${Errors}
    StrCpy $PassiveMode "1"
  ${EndIf}
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    StrCpy $UpdateMode "1"
  ${EndIf}
  ${GetOptions} $0 "/R" $1
  ${IfNot} ${Errors}
    StrCpy $RelaunchMode "1"
  ${EndIf}
  ${GetOptions} $0 "/ARGS" $1
  ${IfNot} ${Errors}
    StrCpy $RelaunchArgs $1
  ${EndIf}

  ReadRegStr $InstalledVersion HKLM "${UNINSTALL_KEY}" "DisplayVersion"
  ${If} $InstalledVersion != ""
    ${VersionCompare} $InstalledVersion "${VERSION}" $2
    ${If} $2 == 1
      ${IfNot} ${Silent}
        MessageBox MB_OK|MB_ICONSTOP "A newer version of ${PRODUCT_NAME} ($InstalledVersion) is already installed. Downgrades are blocked."
      ${EndIf}
      SetErrorLevel 3
      Quit
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Install"
  SetShellVarContext all
  SetOutPath "$INSTDIR"

  File "${BIN_DIR}\sesame.exe"
  File "${BIN_DIR}\sesame-browser-host.exe"
  File /nonfatal "${BIN_DIR}\sesame-icon.ico"

  Delete "$INSTDIR\verify-updater-artifact.exe"
  Delete "$INSTDIR\cli\sesame.exe"
  RMDir "$INSTDIR\cli"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS\${PRODUCT_NAME}"
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk" "$INSTDIR\sesame.exe" "" "$INSTDIR\sesame.exe" 0

  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "Publisher" "Sesame"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "BundleId" "${BUNDLE_ID}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1

  ${If} $PassiveMode == "1"
    SetAutoClose true
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ${If} $PassiveMode == "1"
  ${OrIf} ${Silent}
    ${If} $UpdateMode == "1"
    ${OrIf} $RelaunchMode == "1"
      Call RunMainBinaryAsUser
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  UnsafeStrCpy $TEMP "$PROGRAMFILES64"
  InitPluginsDir
FunctionEnd

Section "Uninstall"
  SetShellVarContext all
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}

  IfFileExists "$INSTDIR\sesame-browser-host.exe" 0 +2
    nsExec::ExecToLog '"$INSTDIR\sesame-browser-host.exe" unregister'

  Delete "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCT_NAME}"

  Delete "$INSTDIR\sesame.exe"
  Delete "$INSTDIR\sesame-browser-host.exe"
  Delete "$INSTDIR\sesame-icon.ico"
  Delete "$INSTDIR\verify-updater-artifact.exe"
  Delete "$INSTDIR\cli\sesame.exe"
  RMDir "$INSTDIR\cli"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKLM "${UNINSTALL_KEY}"
SectionEnd
