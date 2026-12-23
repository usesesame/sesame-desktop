Unicode true
RequestExecutionLevel user
Name "Sesame Native Trial"
OutFile "${SETUP}"
InstallDir "$LOCALAPPDATA\Programs\Sesame Native Trial"
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\sesame-lattice.exe"
!define MUI_FINISHPAGE_RUN_PARAMETERS "--trial --integrations"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Sesame Native Trial"
  SetShellVarContext current
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${BUNDLE}\sesame-lattice.exe"
  File "${BUNDLE}\sesame-lattice-browser-host.exe"
  File "${BUNDLE}\sesame-lattice-cli.exe"
  File "${BUNDLE}\SHA256SUMS"
  File "${BUNDLE}\LICENSE"
  File "${BUNDLE}\README.md"
  File "${BUNDLE}\Sesame-Trial.cmd"
  SetOutPath "$INSTDIR\assets\src"
  File "${BUNDLE}\assets\src\app.css"
  SetOutPath "$INSTDIR\assets\design"
  File "${BUNDLE}\assets\design\tokens.css"
  SetOutPath "$INSTDIR\assets\design\fonts"
  File "${BUNDLE}\assets\design\fonts\fraunces-latin-full-normal.woff2"
  File "${BUNDLE}\assets\design\fonts\schibsted-grotesk-latin-wght-normal.woff2"
  File "${BUNDLE}\assets\design\fonts\spline-sans-mono-latin-wght-normal.woff2"
  File "${BUNDLE}\assets\design\fonts\OFL-Fraunces.txt"
  File "${BUNDLE}\assets\design\fonts\OFL-SchibstedGrotesk.txt"
  File "${BUNDLE}\assets\design\fonts\OFL-SplineSansMono.txt"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Sesame Native Trial.lnk" "$INSTDIR\sesame-lattice.exe" "--trial --integrations"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SesameNativeTrial" "DisplayName" "Sesame Native Trial"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SesameNativeTrial" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$INSTDIR\sesame-lattice.exe"
  Delete "$INSTDIR\sesame-lattice-browser-host.exe"
  Delete "$INSTDIR\sesame-lattice-cli.exe"
  Delete "$INSTDIR\SHA256SUMS"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\Sesame-Trial.cmd"
  Delete "$INSTDIR\assets\src\app.css"
  Delete "$INSTDIR\assets\design\tokens.css"
  Delete "$INSTDIR\assets\design\fonts\fraunces-latin-full-normal.woff2"
  Delete "$INSTDIR\assets\design\fonts\schibsted-grotesk-latin-wght-normal.woff2"
  Delete "$INSTDIR\assets\design\fonts\spline-sans-mono-latin-wght-normal.woff2"
  Delete "$INSTDIR\assets\design\fonts\OFL-Fraunces.txt"
  Delete "$INSTDIR\assets\design\fonts\OFL-SchibstedGrotesk.txt"
  Delete "$INSTDIR\assets\design\fonts\OFL-SplineSansMono.txt"
  RMDir "$INSTDIR\assets\design\fonts"
  RMDir "$INSTDIR\assets\design"
  RMDir "$INSTDIR\assets\src"
  RMDir "$INSTDIR\assets"
  Delete "$SMPROGRAMS\Sesame Native Trial.lnk"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SesameNativeTrial"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
