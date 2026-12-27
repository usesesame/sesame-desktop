[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [string]$Program
)

$ErrorActionPreference = 'Stop'

Add-Type -Namespace Sesame -Name Screen -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string className, string title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool AttachThreadInput(uint thread, uint other, bool attach);
[DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint code, uint kind);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern short VkKeyScanW(char letter);
'@

$keys = @{ shift = 0xA0; ctrl = 0xA2; Tab = 0x09; Return = 0x0D }
$alt = 0x12
$politeTries = 8
$script:window = [IntPtr]::Zero

function Find-Window {
  $window = [IntPtr]::Zero
  while ($true) {
    $window = [Sesame.Screen]::FindWindowExW([IntPtr]::Zero, $window, [NullString]::Value, 'Sesame')
    if ($window -eq [IntPtr]::Zero) { return $null }
    if (-not [Sesame.Screen]::IsWindowVisible($window)) { continue }
    $owner = [uint32]0
    $null = [Sesame.Screen]::GetWindowThreadProcessId($window, [ref]$owner)
    $process = Get-Process -Id $owner -ErrorAction SilentlyContinue
    if ($process -and $process.Path -eq $Program) { return @{ Window = $window; Process = $owner } }
  }
}

function Send-Key {
  param([int]$Key, [bool]$Pressed)
  $flags = if ($Pressed) { 0 } else { 2 }
  $scan = [Sesame.Screen]::MapVirtualKeyW([uint32]$Key, 0)
  [Sesame.Screen]::keybd_event([byte]$Key, [byte]$scan, [uint32]$flags, [UIntPtr]::Zero)
}

function Send-Chord {
  param([int[]]$Chord)
  if ([Sesame.Screen]::GetForegroundWindow() -ne $script:window) { throw 'Another window took the keyboard.' }
  foreach ($key in $Chord) { Send-Key $key $true }
  [array]::Reverse($Chord)
  foreach ($key in $Chord) { Send-Key $key $false }
  Start-Sleep -Milliseconds 30
}

function Request-Foreground {
  param([IntPtr]$Window)
  $own = [Sesame.Screen]::GetCurrentThreadId()
  $process = [uint32]0
  $front = [Sesame.Screen]::GetWindowThreadProcessId([Sesame.Screen]::GetForegroundWindow(), [ref]$process)
  $attached = $front -ne 0 -and $front -ne $own -and [Sesame.Screen]::AttachThreadInput($own, $front, $true)
  $null = [Sesame.Screen]::SetForegroundWindow($Window)
  if ($attached) { $null = [Sesame.Screen]::AttachThreadInput($own, $front, $false) }
}

function Request-ForegroundAsTyped {
  param([IntPtr]$Window)
  Send-Key $alt $true
  $null = [Sesame.Screen]::SetForegroundWindow($Window)
  Send-Key $alt $false
}

function Set-Focus {
  $deadline = (Get-Date).AddSeconds(60)
  $tries = 0
  $shown = $false
  while ((Get-Date) -lt $deadline) {
    $found = Find-Window
    if ($found) {
      $shown = $true
      $script:window = $found.Window
      if ([Sesame.Screen]::GetForegroundWindow() -eq $script:window) { return $found.Process }
      $tries += 1
      if ($tries -le $politeTries) { Request-Foreground $script:window } else { Request-ForegroundAsTyped $script:window }
    }
    Start-Sleep -Milliseconds 250
  }
  if (-not $shown) { throw 'The app showed no window within a minute.' }
  $holder = [uint32]0
  $null = [Sesame.Screen]::GetWindowThreadProcessId([Sesame.Screen]::GetForegroundWindow(), [ref]$holder)
  $name = (Get-Process -Id $holder -ErrorAction SilentlyContinue).Name
  if (-not $name) { $name = 'another program' }
  throw "The app showed its window, but $name kept the keyboard for a minute."
}

function Invoke-Action {
  param([string]$Action, [string]$Value)
  switch ($Action) {
    'focus' { return Set-Focus }
    'press' {
      $chord = foreach ($name in $Value.Split('+')) {
        if ($keys.ContainsKey($name)) { $keys[$name] } else { [Sesame.Screen]::VkKeyScanW([char]$name) -band 0xFF }
      }
      Send-Chord @($chord)
    }
    'type' {
      foreach ($letter in $Value.ToCharArray()) {
        $code = [Sesame.Screen]::VkKeyScanW($letter)
        if ($code -eq -1) { throw 'The keyboard has no key for one of the letters.' }
        $chord = @($code -band 0xFF)
        if ($code -band 0x100) { $chord = @($keys.shift) + $chord }
        if ($code -band 0x600) { throw 'One of the letters needs more than the shift key.' }
        Send-Chord $chord
      }
    }
    default { throw "Unknown action $Action." }
  }
}

while ($null -ne ($line = [Console]::In.ReadLine())) {
  try {
    $asked = $line | ConvertFrom-Json
    $reply = @{ ok = $true; value = Invoke-Action $asked.action $asked.value }
  } catch {
    $reply = @{ ok = $false; error = $_.Exception.Message }
  }
  [Console]::Out.WriteLine(($reply | ConvertTo-Json -Compress))
}
