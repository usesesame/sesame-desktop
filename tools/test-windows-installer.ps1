[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [string]$InstallerPath
)

$ErrorActionPreference = 'Stop'

$productName = 'Sesame'
$expectedDirectory = Join-Path $env:ProgramFiles $productName
$untrustedDirectory = Join-Path $env:SystemDrive 'SesameUntrustedOldInstall'
$decoyMarker = Join-Path $env:RUNNER_TEMP 'sesame-old-uninstaller-ran.txt'
$uninstallKeys = @(
  "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$productName",
  "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\$productName"
)

function Assert-True {
  param([bool]$Condition, [string]$Message)
  if (-not $Condition) { throw $Message }
  Write-Host "ok: $Message"
}

function Invoke-Installer {
  param([string]$Path, [string[]]$Arguments)
  $process = Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru
  $null = $process.Handle
  if (-not $process.WaitForExit(300000)) {
    $process.Kill()
    throw "$Path $Arguments did not finish within 5 minutes."
  }
  return $process.ExitCode
}

function Start-FileHolder {
  param([string]$Path, [string]$Share, [int]$Seconds = 900, [switch]$OnlyMapped)
  $ready = Join-Path $env:RUNNER_TEMP "sesame-file-holder-$([guid]::NewGuid()).txt"
  $steps = @("`$file = [IO.File]::Open('$Path', 'Open', 'Read', '$Share')")
  if ($OnlyMapped) {
    $steps += "`$map = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateFromFile(`$file, [NullString]::Value, 0, 'Read', `$null, 'None', `$true)"
    $steps += "`$view = `$map.CreateViewAccessor(0, 0, 'Read')"
    $steps += '$file.Dispose()'
  }
  $steps += "[IO.File]::WriteAllText('$ready', 'ready')", "Start-Sleep $Seconds", '$file.Dispose()', 'Start-Sleep 900'
  $script = "`$ErrorActionPreference = 'Stop'; $($steps -join '; ')"
  $holder = Start-Process -FilePath powershell -ArgumentList '-NoProfile', '-Command', "`"$script`"" -WindowStyle Hidden -PassThru
  $null = $holder.Handle
  $deadline = (Get-Date).AddSeconds(60)
  while (-not (Test-Path -LiteralPath $ready)) {
    if ($holder.HasExited -or (Get-Date) -gt $deadline) { throw "The program that holds $Path did not start." }
    Start-Sleep -Milliseconds 100
  }
  Remove-Item -LiteralPath $ready -Force
  return $holder
}

function Stop-FileHolder {
  param($Holder)
  Stop-Process -Id $Holder.Id -Force
  $Holder.WaitForExit()
}

function Start-InstalledApp {
  $app = Start-Process -FilePath $installedProgram -PassThru
  $null = $app.Handle
  $deadline = (Get-Date).AddSeconds(60)
  while ($app.MainWindowHandle -eq [IntPtr]::Zero) {
    if ($app.HasExited -or (Get-Date) -gt $deadline) { throw 'The installed app did not open a window.' }
    Start-Sleep -Milliseconds 100
    $app.Refresh()
  }
  return $app
}

function Get-ProgramHash { (Get-FileHash -LiteralPath $installedProgram -Algorithm SHA256).Hash }

function Invoke-WhenFree {
  param([scriptblock]$Action)
  $deadline = (Get-Date).AddSeconds(30)
  while ($true) {
    try { return & $Action } catch {
      if ((Get-Date) -gt $deadline) { throw }
      Start-Sleep -Milliseconds 200
    }
  }
}

function Set-OldProgram {
  $program = Invoke-WhenFree { [IO.File]::Open($installedProgram, 'Open', 'Write', 'ReadWrite, Delete') }
  $null = $program.Seek(0, 'End')
  $program.WriteByte(0)
  $program.Dispose()
  $hash = Get-ProgramHash
  Assert-True ($hash -ne $shippedHash) 'the installed app file differs from the one in the installer'
  return $hash
}

function Get-TerminalPathCount {
  $value = [Environment]::GetEnvironmentVariable('Path', 'Machine')
  return @($value.Split(';') | Where-Object { $_.TrimEnd('\') -ieq (Join-Path $expectedDirectory 'cli') }).Count
}

function Get-InstalledFiles {
  return @(Get-ChildItem -LiteralPath $expectedDirectory -Recurse -File | ForEach-Object { "$($_.FullName) $($_.Length)" } | Sort-Object) -join "`n"
}

function Get-ProtectedCopies {
  Get-ChildItem -LiteralPath $env:ProgramFiles -Directory -Filter "$productName-uninstall-*" |
    ForEach-Object { Join-Path $_.FullName 'uninstall-copy.exe' } |
    Where-Object { Test-Path -LiteralPath $_ }
}

function Invoke-RegisteredUninstall {
  param([string]$Name, [string]$Suffix = '')
  $command = (Get-ItemProperty -LiteralPath (Get-UninstallKey)).$Name
  Assert-True ($command -match '^"(?<path>[^"]+)" (?<arguments>.+)$') "$Name names a quoted program and its options"
  $path = $Matches.path
  $arguments = $Matches.arguments + $Suffix
  Assert-True ($path -eq (Join-Path $expectedDirectory 'uninstall.exe')) "$Name starts the installed uninstaller"
  $copiesBefore = @(Get-ProtectedCopies)
  $code = Invoke-Installer $path @($arguments)
  Assert-True ($code -eq 0) "$Name$Suffix exits 0, got $code"
  $copies = @(Get-ProtectedCopies | Where-Object { $copiesBefore -notcontains $_ })
  Assert-True ($copies.Count -eq 1) "$Name$Suffix starts one copy from Program Files, got $($copies.Count)"
  $deadline = (Get-Date).AddSeconds(120)
  while ((Get-Process -Name 'uninstall-copy' -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 500
  }
  Assert-True ($null -eq (Get-Process -Name 'uninstall-copy' -ErrorAction SilentlyContinue)) "$Name$Suffix finishes by itself"
  Assert-True ($null -eq (Get-UninstallKey)) "$Name$Suffix removes the uninstall key"
  Assert-True (-not (Test-Path -LiteralPath $expectedDirectory)) "$Name$Suffix removes the install folder"
}

function Get-UninstallKey {
  foreach ($key in $uninstallKeys) {
    if (Test-Path -LiteralPath $key) { return $key }
  }
  return $null
}

function Get-InstallLocationKey {
  foreach ($root in 'HKLM:\SOFTWARE\WOW6432Node', 'HKLM:\SOFTWARE') {
    foreach ($vendor in Get-ChildItem -LiteralPath $root -ErrorAction SilentlyContinue) {
      $candidate = Join-Path $vendor.PSPath $productName
      if (-not (Test-Path -LiteralPath $candidate)) { continue }
      $location = (Get-Item -LiteralPath $candidate).GetValue('')
      if ($location -eq $expectedDirectory) { return $candidate }
    }
  }
  return $null
}

Add-Type -TypeDefinition @"
public sealed class PluginFolderLog {
  private readonly System.IO.FileSystemWatcher watcher;
  private readonly System.Collections.Concurrent.ConcurrentQueue<string> names = new System.Collections.Concurrent.ConcurrentQueue<string>();
  public PluginFolderLog(string directory, string pattern) {
    watcher = new System.IO.FileSystemWatcher(directory, pattern);
    watcher.NotifyFilter = System.IO.NotifyFilters.DirectoryName;
    watcher.Created += (sender, created) => names.Enqueue(created.Name);
    watcher.EnableRaisingEvents = true;
  }
  public string[] Names { get { return names.ToArray(); } }
}
"@

$installer = (Resolve-Path -LiteralPath $InstallerPath).Path
$userFolderLog = New-Object PluginFolderLog $env:TEMP, 'ns*.tmp'
$uninstallerCopyLog = New-Object PluginFolderLog $env:TEMP, '~nsu*.tmp'
$protectedFolderLog = New-Object PluginFolderLog $env:ProgramFiles, 'ns*.tmp'
Remove-Item -LiteralPath $decoyMarker -Force -ErrorAction SilentlyContinue

Write-Host 'Fresh silent install'
$code = Invoke-Installer $installer @('/S')
Assert-True ($code -eq 0) "the silent install exits 0, got $code"
$uninstallKey = Get-UninstallKey
Assert-True ($null -ne $uninstallKey) 'the install writes its uninstall key'
$uninstall = Get-ItemProperty -LiteralPath $uninstallKey
$mainBinary = $uninstall.MainBinaryName
$version = $uninstall.DisplayVersion
Assert-True ($uninstall.InstallLocation.Trim('"') -eq $expectedDirectory) "the install location is $expectedDirectory"
Assert-True (Test-Path -LiteralPath (Join-Path $expectedDirectory $mainBinary)) "$mainBinary is installed in Program Files"
Assert-True (Test-Path -LiteralPath (Join-Path $expectedDirectory 'uninstall.exe')) 'the uninstaller is installed in Program Files'
$locationKey = Get-InstallLocationKey
Assert-True ($null -ne $locationKey) 'the install records its location'

Write-Host 'Install while Sesame and other programs run'
$installedProgram = Join-Path $expectedDirectory $mainBinary
$shippedHash = Get-ProgramHash
$otherDirectory = Join-Path $env:SystemDrive 'SesameOtherProgram'
New-Item -ItemType Directory -Path $otherDirectory -Force | Out-Null
$otherProgram = Join-Path $otherDirectory $mainBinary
Copy-Item -LiteralPath (Join-Path $env:SystemRoot 'System32\PING.EXE') -Destination $otherProgram
$namesake = Start-Process -FilePath $otherProgram -ArgumentList '-n', '900', '127.0.0.1' -WindowStyle Hidden -PassThru
$null = $namesake.Handle
$reader = Start-FileHolder $installedProgram 'ReadWrite, Delete'
$app = Start-InstalledApp
$code = Invoke-Installer $installer @('/S')
Assert-True ($code -eq 0) "the install over an open app exits 0, got $code"
Assert-True $app.HasExited 'the install closes the open app'
Assert-True (-not $reader.HasExited) 'the install leaves a program that reads the app file open'
Assert-True (-not $namesake.HasExited) "the install leaves another program called $mainBinary open"

$app = Start-InstalledApp
$code = Invoke-Installer $installer @('/P', '/UPDATE')
Assert-True ($code -eq 0) "an update over an open app exits 0 without a question, got $code"
Assert-True $app.HasExited 'an update closes the open app'
Assert-True (-not $reader.HasExited) 'an update leaves a program that reads the app file open'

Write-Host 'Install while another program keeps the app file'
$null = Set-OldProgram
$visitor = Start-FileHolder $installedProgram 'Read' 6
$code = Invoke-Installer $installer @('/S')
Assert-True ($code -eq 0) "the install waits for a program that keeps the file for a moment, got $code"
Assert-True ((Get-ProgramHash) -eq $shippedHash) 'the install replaces the app after the wait'
Assert-True (-not $visitor.HasExited) 'the install leaves the program it waited for'
Stop-FileHolder $visitor
$oldHash = Set-OldProgram
Set-ItemProperty -LiteralPath $uninstallKey -Name 'DisplayVersion' -Value '0.0.1'
foreach ($onlyMapped in $false, $true) {
  $kind = if ($onlyMapped) { 'has the app file in memory' } else { 'keeps the app file open' }
  $share = if ($onlyMapped) { 'ReadWrite, Delete' } else { 'Read' }
  $keeper = Start-FileHolder $installedProgram $share -OnlyMapped:$onlyMapped
  $filesBefore = Get-InstalledFiles
  $code = Invoke-Installer $installer @('/S')
  Assert-True ($code -eq 2) "the install stops when a program $kind, got $code"
  Assert-True ((Get-ProgramHash) -eq $oldHash) "the old app stays when a program $kind"
  Assert-True ((Get-ItemProperty -LiteralPath $uninstallKey).DisplayVersion -eq '0.0.1') "the old version stays recorded when a program $kind"
  Assert-True ((Get-InstalledFiles) -eq $filesBefore) "every file stays when a program $kind"
  Assert-True (-not $keeper.HasExited) "the install leaves a program that $kind"
  Stop-FileHolder $keeper
}

Write-Host 'Uninstall while another program keeps the app file'
$keeper = Start-FileHolder $installedProgram 'Read'
$filesBefore = Get-InstalledFiles
$code = Invoke-Installer (Join-Path $expectedDirectory 'uninstall.exe') @('/S', "_?=$expectedDirectory")
Assert-True ($code -eq 2) "the uninstall stops when it cannot remove the app, got $code"
Assert-True ((Get-InstalledFiles) -eq $filesBefore) 'the uninstall that stopped left every file in place'
Assert-True ((Get-TerminalPathCount) -eq 1) 'the uninstall that stopped left the sesame command on the Path'
Assert-True ((Get-UninstallKey) -eq $uninstallKey) 'the uninstall that stopped left Sesame in the installed apps list'
Assert-True (-not $keeper.HasExited) 'the uninstall leaves the program that keeps the file open'
Stop-FileHolder $keeper
Set-ItemProperty -LiteralPath $installedProgram -Name 'IsReadOnly' -Value $true
$code = Invoke-Installer $installer @('/S')
Assert-True ($code -eq 0) "the install exits 0 once the file is free, even if it is read-only, got $code"
Assert-True ((Get-ProgramHash) -eq $shippedHash) 'the next install replaces the app'
Assert-True ((Get-ItemProperty -LiteralPath $uninstallKey).DisplayVersion -eq $version) 'the next install records its version'

Write-Host 'Silent uninstall'
$app = Start-InstalledApp
$code = Invoke-Installer (Join-Path $expectedDirectory 'uninstall.exe') @('/S', "_?=$expectedDirectory")
Assert-True ($code -eq 0) "the silent uninstall exits 0, got $code"
Assert-True $app.HasExited 'the uninstall closes the open app'
Assert-True (-not $reader.HasExited) 'the uninstall leaves a program that reads the app file open'
Assert-True (-not $namesake.HasExited) "the uninstall leaves another program called $mainBinary open"
$reader, $namesake | ForEach-Object { Stop-FileHolder $_ }
Remove-Item -LiteralPath $otherDirectory -Recurse -Force
Assert-True (-not (Test-Path -LiteralPath (Join-Path $expectedDirectory $mainBinary))) "$mainBinary is removed"
Assert-True ($null -eq (Get-UninstallKey)) 'the uninstall key is removed'
Remove-Item -LiteralPath $expectedDirectory -Recurse -Force -ErrorAction SilentlyContinue

Write-Host 'Uninstall with the registered commands'
$code = Invoke-Installer $installer @('/S')
Assert-True ($code -eq 0) "the install before the quiet command exits 0, got $code"
Invoke-RegisteredUninstall 'QuietUninstallString'
$code = Invoke-Installer $installer @('/S')
Assert-True ($code -eq 0) "the install before the plain command exits 0, got $code"
Invoke-RegisteredUninstall 'UninstallString' ' /S'
$copies = @(Get-ProtectedCopies)
foreach ($copy in $copies) {
  $writers = @((Get-Acl -LiteralPath $copy).Access | Where-Object {
    $_.AccessControlType -eq 'Allow' -and
    $_.IdentityReference.Value -match '^(BUILTIN\\Users|Everyone|NT AUTHORITY\\Authenticated Users)$' -and
    ($_.FileSystemRights -band [System.Security.AccessControl.FileSystemRights]::Write)
  })
  Assert-True ($writers.Count -eq 0) 'an ordinary user cannot write to the uninstaller copy'
}
$pending = @((Get-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager').PendingFileRenameOperations)
function Test-RemovedAtRestart {
  param([string]$Path)
  for ($index = 0; $index -lt $pending.Count; $index += 2) {
    if ($pending[$index].EndsWith("\??\$Path", [StringComparison]::OrdinalIgnoreCase) -and [string]::IsNullOrEmpty($pending[$index + 1])) { return $true }
  }
  return $false
}
$recorded = @($pending | Where-Object { $_ -like "*$productName-uninstall-*" }) -join ', '
foreach ($copy in $copies) {
  Assert-True (Test-RemovedAtRestart $copy) "Windows removes the uninstaller copy at the next restart, recorded: $recorded"
  Assert-True (Test-RemovedAtRestart (Split-Path -Parent $copy)) 'Windows removes the folder of the copy at the next restart'
}

Write-Host 'Reinstall over an old record outside Program Files'
New-Item -ItemType Directory -Path $untrustedDirectory -Force | Out-Null
$escapedMarker = $decoyMarker.Replace('\', '\\')
$decoySource = @"
public static class Decoy {
  public static int Main(string[] args) {
    System.IO.File.WriteAllText("$escapedMarker", string.Join(" ", args));
    return 0;
  }
}
"@
Add-Type -TypeDefinition $decoySource -OutputAssembly (Join-Path $untrustedDirectory 'uninstall.exe') -OutputType ConsoleApplication
Set-Content -LiteralPath (Join-Path $untrustedDirectory $mainBinary) -Value 'fictional old binary'
Set-Content -LiteralPath (Join-Path $untrustedDirectory 'keep.txt') -Value 'fictional user file'

function Set-OldRecord {
  param([string]$Directory)
  if (Test-Path -LiteralPath (Join-Path $expectedDirectory 'uninstall.exe')) {
    $code = Invoke-Installer (Join-Path $expectedDirectory 'uninstall.exe') @('/S', "_?=$expectedDirectory")
    Assert-True ($code -eq 0) "the current install uninstalls before the next case, got $code"
  }
  Remove-Item -LiteralPath $expectedDirectory -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -Path $uninstallKey -Force | Out-Null
  Set-ItemProperty -LiteralPath $uninstallKey -Name 'DisplayVersion' -Value $version
  Set-ItemProperty -LiteralPath $uninstallKey -Name 'UninstallString' -Value "`"$Directory\uninstall.exe`""
  New-Item -Path $locationKey -Force | Out-Null
  Set-ItemProperty -LiteralPath $locationKey -Name '(default)' -Value $Directory
}

Set-OldRecord $untrustedDirectory
$code = Invoke-Installer $installer @('/P')
Assert-True ($code -eq 0) "the passive reinstall exits 0, got $code"
Assert-True (-not (Test-Path -LiteralPath $decoyMarker)) 'the old uninstaller outside Program Files never runs'
$kept = @($mainBinary, 'uninstall.exe', 'keep.txt') | Where-Object { Test-Path -LiteralPath (Join-Path $untrustedDirectory $_) }
Assert-True ($kept.Count -eq 3) 'nothing is removed from the old directory outside Program Files'
Assert-True (Test-Path -LiteralPath (Join-Path $expectedDirectory $mainBinary)) "$mainBinary is installed in Program Files"
Assert-True ((Get-ItemProperty -LiteralPath $uninstallKey).InstallLocation.Trim('"') -eq $expectedDirectory) 'the uninstall key points at Program Files'

Write-Host 'Reinstall over an old install inside Program Files'
$trustedOldDirectory = Join-Path $env:ProgramFiles 'SesameOldInstall'
New-Item -ItemType Directory -Path $trustedOldDirectory -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $untrustedDirectory 'uninstall.exe') -Destination (Join-Path $trustedOldDirectory 'uninstall.exe')
Set-OldRecord $trustedOldDirectory
$code = Invoke-Installer $installer @('/P')
Assert-True ($code -eq 0) "the passive reinstall over a Program Files install exits 0, got $code"
Assert-True (Test-Path -LiteralPath $decoyMarker) 'the old uninstaller inside Program Files runs'
Assert-True (-not (Test-Path -LiteralPath $trustedOldDirectory)) 'the old Program Files directory is removed after its uninstaller succeeds'
Assert-True (Test-Path -LiteralPath (Join-Path $expectedDirectory $mainBinary)) "$mainBinary is installed in Program Files"
Remove-Item -LiteralPath $decoyMarker -Force

Write-Host 'Reinstall over a recorded traversal path'
Set-OldRecord (Join-Path $env:ProgramFiles "..\$(Split-Path -Leaf $untrustedDirectory)")
$code = Invoke-Installer $installer @('/P')
Assert-True ($code -eq 0) "the passive reinstall over a traversal path exits 0, got $code"
Assert-True (-not (Test-Path -LiteralPath $decoyMarker)) 'a traversal path into Program Files does not run the old uninstaller'
Assert-True (Test-Path -LiteralPath (Join-Path $untrustedDirectory 'uninstall.exe')) 'the old uninstaller behind the traversal path is left in place'
Assert-True (Test-Path -LiteralPath (Join-Path $expectedDirectory $mainBinary)) "$mainBinary is installed in Program Files"

Invoke-WhenFree { Remove-Item -LiteralPath $installedProgram -Force }
$code = Invoke-Installer (Join-Path $expectedDirectory 'uninstall.exe') @('/S', "_?=$expectedDirectory")
Assert-True ($code -eq 0) "the final uninstall exits 0 although the app file is already gone, got $code"
Assert-True ($null -eq (Get-UninstallKey)) 'the final uninstall removes the uninstall key'
Remove-Item -LiteralPath $expectedDirectory, $untrustedDirectory, $trustedOldDirectory -Recurse -Force -ErrorAction SilentlyContinue

Write-Host 'Plugin folders of every run above'
$controlFolder = Join-Path $env:TEMP 'nscontrol.tmp'
New-Item -ItemType Directory -Path $controlFolder -Force | Out-Null
Start-Sleep -Seconds 2
Remove-Item -LiteralPath $controlFolder -Force
Assert-True ($userFolderLog.Names -contains 'nscontrol.tmp') 'a new folder in the user temporary folder is noticed'
$userFolders = @($userFolderLog.Names | Where-Object { $_ -ne 'nscontrol.tmp' })
Assert-True ($userFolders.Count -eq 0) "no plugin folder appears where the user can write, got $($userFolders -join ', ')"
Assert-True ($uninstallerCopyLog.Names.Count -eq 0) "no uninstaller copy appears where the user can write, got $($uninstallerCopyLog.Names -join ', ')"
Assert-True ($protectedFolderLog.Names.Count -gt 0) 'the plugin folders appear in Program Files'
$left = @(Get-ChildItem -LiteralPath $env:ProgramFiles -Directory -Filter 'ns*.tmp')
Assert-True ($left.Count -eq 0) "no plugin folder is left in Program Files, got $($left.Name -join ', ')"
Write-Host 'Installer lifecycle passed'
