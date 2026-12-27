[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [string]$CurrentInstaller,

  [Parameter(Mandatory = $true)]
  [string]$NativeInstaller,

  [switch]$AllowMachineChanges
)

$ErrorActionPreference = 'Stop'

if ($env:GITHUB_ACTIONS -ne 'true' -and -not $AllowMachineChanges) {
  throw 'This test installs and removes Sesame for the whole machine. Run it in CI, or on a throwaway machine with -AllowMachineChanges.'
}

$folder = Join-Path $env:ProgramFiles 'Sesame'
$profileFolder = Join-Path $env:LOCALAPPDATA 'app.usesesame.desktop'
$profileLock = Join-Path $profileFolder 'profile.lock'
$terminalFolder = Join-Path $folder 'cli'
$program = Join-Path $folder 'sesame.exe'
$uninstallKeys = @(
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Sesame',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Sesame'
)
$hostKey = 'HKCU:\Software\Google\Chrome\NativeMessagingHosts\app.usesesame.browser'

function Assert-True {
  param([bool]$Condition, [string]$Message)
  if (-not $Condition) { throw "Failed: $Message" }
  Write-Host "ok: $Message"
}

function Invoke-Program {
  param([string]$Path, [string[]]$Arguments)
  $process = Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru
  $null = $process.Handle
  if (-not $process.WaitForExit(300000)) {
    $process.Kill()
    throw "$Path $Arguments did not finish within 5 minutes."
  }
  return $process.ExitCode
}

function Get-TerminalPathCount {
  $value = [Environment]::GetEnvironmentVariable('Path', 'Machine')
  return @($value.Split(';') | Where-Object { $_.TrimEnd('\') -ieq $terminalFolder }).Count
}

function Get-InstalledHash { (Get-FileHash -LiteralPath $program -Algorithm SHA256).Hash }

Add-Type -Namespace Sesame -Name Windows -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool GetWindowDisplayAffinity(IntPtr window, out uint affinity);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string className, string title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
'@

function Find-SesameWindow {
  param([int]$ProcessId)
  $window = [IntPtr]::Zero
  while ($true) {
    $window = [Sesame.Windows]::FindWindowExW([IntPtr]::Zero, $window, [NullString]::Value, 'Sesame')
    if ($window -eq [IntPtr]::Zero) { return $window }
    $owner = [uint32]0
    $null = [Sesame.Windows]::GetWindowThreadProcessId($window, [ref]$owner)
    if ($owner -eq $ProcessId -and [Sesame.Windows]::IsWindowVisible($window)) { return $window }
  }
}

function Test-LeftOutOfCapture {
  param([IntPtr]$Window)
  $affinity = [uint32]0
  return [Sesame.Windows]::GetWindowDisplayAffinity($Window, [ref]$affinity) -and $affinity -eq 0x11
}

function Test-ProfileHeld {
  $file = [IO.File]::Open($profileLock, 'Open', 'ReadWrite', 'ReadWrite, Delete')
  try {
    $file.Lock(0, 1)
    $file.Unlock(0, 1)
    return $false
  } catch [IO.IOException] {
    return $true
  } finally {
    $file.Dispose()
  }
}

function Install-App {
  param([string]$Installer, [string]$Name)
  $code = Invoke-Program $Installer @('/S')
  Assert-True ($code -eq 0) "$Name installs over what was there, got $code"
  $keys = @($uninstallKeys | Where-Object { Test-Path -LiteralPath $_ })
  Assert-True ($keys.Count -eq 1) "$Name leaves one entry in the installed apps list"
  $entry = Get-ItemProperty -LiteralPath $keys[0]
  Assert-True ($entry.InstallLocation.Trim('"') -eq $folder) "$Name is installed in $folder"
  Assert-True ($entry.MainBinaryName -eq 'sesame.exe') "$Name keeps the program name"
  foreach ($file in 'sesame.exe', 'sesame-browser-host.exe', 'cli\sesame.exe', 'uninstall.exe') {
    Assert-True (Test-Path -LiteralPath (Join-Path $folder $file)) "$Name installs $file"
  }
  Assert-True ((Get-TerminalPathCount) -eq 1) "$Name leaves the sesame command on the Path once"
  $help = & (Join-Path $terminalFolder 'sesame.exe') --help
  Assert-True ($LASTEXITCODE -eq 0 -and ($help -join "`n") -match '(?m)^\s*sesame list\s*$') "$Name answers sesame --help"
  return $entry.DisplayVersion
}

function Test-Launch {
  param([string]$Name)
  $process = Start-Process -FilePath $program -PassThru
  $null = $process.Handle
  try {
    $deadline = (Get-Date).AddSeconds(60)
    do {
      Start-Sleep -Milliseconds 500
      $process.Refresh()
      if ($process.HasExited) { throw "Failed: $Name stopped by itself with exit code $($process.ExitCode)." }
      $registered = Test-Path -LiteralPath $hostKey
      $window = Find-SesameWindow $process.Id
      $opened = $window -ne [IntPtr]::Zero
    } until (($registered -and $opened) -or (Get-Date) -gt $deadline)
    Assert-True $opened "$Name opens a window"
    $hidden = (Get-Date).AddSeconds(5)
    while (-not (Test-LeftOutOfCapture $window) -and (Get-Date) -lt $hidden) { Start-Sleep -Milliseconds 100 }
    Assert-True (Test-LeftOutOfCapture $window) "$Name keeps its window out of screenshots"
    Assert-True $registered "$Name registers its browser helper"
    $manifest = (Get-Item -LiteralPath $hostKey).GetValue('')
    $helper = (Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json).path
    Assert-True ($helper -eq (Join-Path $folder 'sesame-browser-host.exe')) "$Name points browsers at the installed helper"
    Assert-True (Test-Path -LiteralPath $profileLock) "$Name uses the shared profile folder"
    Assert-True (Test-ProfileHeld) "$Name holds the profile while it runs"
  } finally {
    if (-not $process.HasExited) {
      $null = $process.CloseMainWindow()
      if (-not $process.WaitForExit(15000)) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
    }
  }
  Assert-True (-not (Test-ProfileHeld)) "$Name lets go of the profile when it stops"
}

function Open-App {
  param([string]$Name)
  $process = Start-Process -FilePath $program -PassThru
  $null = $process.Handle
  $deadline = (Get-Date).AddSeconds(60)
  while ((Find-SesameWindow $process.Id) -eq [IntPtr]::Zero) {
    if ($process.HasExited -or (Get-Date) -gt $deadline) { throw "Failed: $Name did not open a window." }
    Start-Sleep -Milliseconds 100
  }
  return $process
}

function Start-FileReader {
  $ready = Join-Path ([IO.Path]::GetTempPath()) "sesame-file-reader-$([guid]::NewGuid()).txt"
  $script = "`$file = [IO.File]::Open('$program', 'Open', 'Read', 'ReadWrite, Delete'); [IO.File]::WriteAllText('$ready', 'ready'); Start-Sleep 900"
  $process = Start-Process -FilePath powershell -ArgumentList '-NoProfile', '-Command', "`"$script`"" -WindowStyle Hidden -PassThru
  $null = $process.Handle
  $deadline = (Get-Date).AddSeconds(60)
  while (-not (Test-Path -LiteralPath $ready)) {
    if ($process.HasExited -or (Get-Date) -gt $deadline) { throw "The program that reads $program did not start." }
    Start-Sleep -Milliseconds 100
  }
  Remove-Item -LiteralPath $ready -Force
  return $process
}

function Stop-FileReader {
  param($Process)
  Stop-Process -Id $Process.Id -Force
  $Process.WaitForExit()
}

if (Test-Path -LiteralPath $folder) { throw "$folder already exists, so this machine is not clean." }
if (Test-Path -LiteralPath $profileFolder) { throw "$profileFolder already exists, so this machine is not clean." }

Write-Host 'Current app'
$currentVersion = Install-App $CurrentInstaller 'the current app'
$currentHash = Get-InstalledHash
Test-Launch 'the current app'

Write-Host 'Switch to the native app'
$reader = Start-FileReader
$open = Open-App 'the current app'
$nativeVersion = Install-App $NativeInstaller 'the native app'
Assert-True $open.HasExited 'the native installer closes the open app'
Assert-True (-not $reader.HasExited) 'the native installer leaves a program that reads the app file open'
Stop-FileReader $reader
$nativeHash = Get-InstalledHash
Assert-True ($nativeVersion -eq $currentVersion) 'both apps carry the same version'
Assert-True ($nativeHash -ne $currentHash) 'the native app replaced the current one'
Assert-True (-not (Test-Path -LiteralPath (Join-Path $folder 'verify-updater-artifact.exe'))) 'the native app leaves no program it does not use'
foreach ($licence in 'LICENSE', 'OFL-Fraunces.txt', 'OFL-SchibstedGrotesk.txt', 'OFL-SplineSansMono.txt') {
  Assert-True (Test-Path -LiteralPath (Join-Path $folder "licenses\$licence")) "the native app brings $licence"
}
Test-Launch 'the native app'
$details = (Get-Item -LiteralPath $program).VersionInfo
Assert-True ($details.ProductName -eq 'Sesame' -and $details.ProductVersion -eq $nativeVersion) 'the native program names itself and its version'

Write-Host 'Go back to the current app'
$null = Install-App $CurrentInstaller 'the current app again'
Assert-True ((Get-InstalledHash) -eq $currentHash) 'the current app is back'
Test-Launch 'the current app again'

Write-Host 'Switch once more and uninstall the native app'
$null = Install-App $NativeInstaller 'the native app again'
$reader = Start-FileReader
$open = Open-App 'the native app'
$code = Invoke-Program (Join-Path $folder 'uninstall.exe') @('/S', "_?=$folder")
Assert-True ($code -eq 0) "the native app uninstalls, got $code"
Assert-True $open.HasExited 'the native uninstaller closes the open app'
Assert-True (-not $reader.HasExited) 'the native uninstaller leaves a program that reads the app file open'
Stop-FileReader $reader
Assert-True (@($uninstallKeys | Where-Object { Test-Path -LiteralPath $_ }).Count -eq 0) 'the uninstall leaves no entry in the installed apps list'
Assert-True (-not (Test-Path -LiteralPath $hostKey)) 'the uninstall removes the browser helper registration'
Assert-True ((Get-TerminalPathCount) -eq 0) 'the uninstall takes the sesame command off the Path'
$left = @(Get-ChildItem -LiteralPath $folder -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -ne 'uninstall.exe' })
Assert-True ($left.Count -eq 0) 'the uninstall leaves no program files'
Assert-True (Test-Path -LiteralPath $profileFolder) 'the uninstall keeps the profile folder'
Write-Host 'Switching between the desktop apps passed'
