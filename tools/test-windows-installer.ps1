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

Write-Host 'Silent uninstall'
$code = Invoke-Installer (Join-Path $expectedDirectory 'uninstall.exe') @('/S', "_?=$expectedDirectory")
Assert-True ($code -eq 0) "the silent uninstall exits 0, got $code"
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

$code = Invoke-Installer (Join-Path $expectedDirectory 'uninstall.exe') @('/S', "_?=$expectedDirectory")
Assert-True ($code -eq 0) "the final uninstall exits 0, got $code"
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
