# Tries an installer as the app and companies use it, without its window: over an older version while
# Loomis runs, again over itself, over a newer one, and gone, without and with the person's data.
#   installer\check.ps1 -Setup <new> -Version <its version> -Program <exe> -Older <older> -Newer <newer>
# It installs Loomis on this computer and removes it with all its data and sign-ins: for a build
# machine, and it refuses where a person uses Loomis. -Trial takes installers made with /DTrial, which
# touch nothing of a person's own Loomis.
param(
  [Parameter(Mandatory)] [string] $Setup,
  [Parameter(Mandatory)] [string] $Version,
  [Parameter(Mandatory)] [string] $Older,
  [Parameter(Mandatory)] [string] $Newer,
  # The program that must be in it.
  [Parameter(Mandatory)] [string] $Program,
  [switch] $Trial
)
$ErrorActionPreference = 'Stop'
$Name = 'Loomis'
$Guid = '{7B0C5C0E-6B0B-4E0B-9D0F-2A9C1B6E4F31}'
if ($Trial) {
  $Name = 'Loomis Trial'
  $Guid = '{5E1B8B1C-3C0B-4B7E-8E0B-6D3B0C1F7A55}'
}
$app = "$env:LOCALAPPDATA\Programs\$Name"
$exe = "$app\Loomis.exe"
$data = "$env:LOCALAPPDATA\$Name"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\${Guid}_is1"
$quiet = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'

function Assert($Holds, $What) {
  if (-not $Holds) { throw "not so: $What" }
  "ok: $What"
}
function Wait-For([scriptblock] $Holds) {
  foreach ($try in 1..60) { if (& $Holds) { return $true }; Start-Sleep -Milliseconds 500 }
  $false
}
function Install($File, $More = @()) {
  $run = Start-Process $File ($quiet + $More) -PassThru
  if (-not $run.WaitForExit(180000)) { throw "$File did not end" }
  $run.ExitCode
}
function Installed { if (Test-Path $key) { (Get-ItemProperty $key).DisplayVersion } }
function Running { @(Get-CimInstance Win32_Process -Filter "Name='Loomis.exe'" | Where-Object ExecutablePath -eq $exe) }
function Remove($More = @()) {
  Start-Process "$app\unins000.exe" ($quiet + $More) -Wait
  Assert (Wait-For { -not (Test-Path $app) }) 'the uninstaller leaves nothing of the program'
  Assert (-not (Test-Path $key)) 'and Windows does not list it any more'
}

if (Test-Path $key) { throw "$Name is installed on this computer already" }
if (-not $Trial) {
  if (Test-Path $data) { throw "$data exists: someone uses Loomis here" }
  if ((cmdkey /list) -match '\.Loomis') { throw 'someone is signed in to Loomis here' }
}
foreach ($file in $Older, $Setup, $Newer) {
  $is = (Get-Item $file).VersionInfo.ProductName.Trim()
  if ($is -ne $Name) { throw "$file installs $is, not $Name" }
}

Assert ((Install $Older) -eq 0) 'the older version installs'
Assert ((Running).Count -eq 0) 'a silent install does not open Loomis'
# A server that nobody is: Loomis shows its sign-in screen.
$open = Start-Process $exe '--profile', 'check', '--server', 'http://127.0.0.1:9' -PassThru
Assert (Wait-For { $open.Refresh(); $open.MainWindowHandle -ne 0 }) 'Loomis opens'
Assert ((Install $Setup '/REOPEN=check') -eq 0) 'the new version installs over it'
Assert $open.HasExited 'the running Loomis was closed'
Assert ($open.ExitCode -eq 0) 'in the normal way'
Assert ((Installed) -eq $Version) "Windows lists $Version"
Assert (Wait-For { (Running).Count -eq 1 }) 'Loomis is open again'
Assert ((Running)[0].CommandLine -match '--profile check') 'with the same profile'
$whole = (Get-FileHash $Program).Hash
Assert ((Get-FileHash $exe).Hash -eq $whole) 'and is the program that was built'

Set-Content "$app\loomis.ico" 'broken'
Assert ((Install $Setup) -eq 0) 'the same version installs again'
Assert ((Get-Item "$app\loomis.ico").Length -gt 1000) 'and puts a broken file back'
Assert ((Running).Count -eq 0) 'without opening Loomis'

# A Loomis that hangs once made every repair and update impossible.
Add-Type -Namespace Loomis -Name Hangs -MemberDefinition '[DllImport("ntdll.dll")] public static extern int NtSuspendProcess(IntPtr process);'
$open = Start-Process $exe '--profile', 'check', '--server', 'http://127.0.0.1:9' -PassThru
Assert (Wait-For { $open.Refresh(); $open.MainWindowHandle -ne 0 }) 'Loomis opens once more'
[void] [Loomis.Hangs]::NtSuspendProcess($open.Handle)
$state = New-TemporaryFile
Assert ((Install $Setup '/WAIT=2', "/STATE=$state") -ne 0) 'one that hangs is not ended without a word'
Assert ((Get-Content $state -Raw).Trim() -eq 'open') 'and the installer says why it stopped'
Assert (-not $open.HasExited) 'and leaves it alone'
Assert ((Install $Setup '/WAIT=2', '/CLOSE', "/STATE=$state") -eq 0) 'with /CLOSE it is ended, and repaired'
Assert $open.HasExited 'the one that hung is gone'
Assert ((Get-Content $state -Raw).Trim() -eq 'done') 'and the installer says that it is done'
Remove-Item $state

# To the top of a disk, where every account may write, away from one that hangs; and back.
$moved = Join-Path "$env:SystemDrive\" (Split-Path $app -Leaf)
$open = Start-Process $exe '--profile', 'check', '--server', 'http://127.0.0.1:9' -PassThru
Assert (Wait-For { $open.Refresh(); $open.MainWindowHandle -ne 0 }) 'Loomis opens before it moves'
[void] [Loomis.Hangs]::NtSuspendProcess($open.Handle)
Assert ((Install $Setup '/WAIT=2', '/CLOSE', "`"/DIR=$moved`"") -eq 0) 'it moves to another folder'
Assert ((Get-FileHash "$moved\Loomis.exe").Hash -eq $whole) 'and is there'
Assert (-not (Test-Path $app)) 'and nowhere else'
Assert ((Installed) -eq $Version) 'and Windows lists it once'
$others = (Get-Acl "$moved\Loomis.exe").Access.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value |
    Where-Object { $_ -notin 'S-1-5-18', 'S-1-5-32-544', [Security.Principal.WindowsIdentity]::GetCurrent().User.Value }
Assert (-not $others) 'and no other account may change it'
Assert ((Install $Setup "`"/DIR=$app`"") -eq 0) 'it moves back'
Assert (-not (Test-Path $moved)) 'and leaves no folder behind'

Assert ((Install $Newer) -eq 0) 'a newer version installs'
$newest = Installed
Assert ((Install $Setup) -ne 0) "over $newest the older one gives up"
Assert ((Installed) -eq $newest) "and $newest stays"

New-Item -ItemType Directory -Force "$data\check" | Out-Null
Set-Content "$data\check\kept" 'x'
if (-not $Trial) { cmdkey /generic:check@http://127.0.0.1:9.Loomis /user:check /pass:check | Out-Null }
Remove
Assert (Test-Path "$data\check\kept") "a person's data stays"
Assert ((Install $Setup) -eq 0) 'Loomis installs anew'
Assert ((Get-FileHash $exe).Hash -eq $whole) 'and is the same program'
if (-not $Trial) { Assert ((cmdkey /list) -match 'check@http://127.0.0.1:9.Loomis') 'the sign-in is still there' }
Remove '/REMOVEDATA'
Assert (-not (Test-Path $data)) 'the data goes when it is asked for'
if (-not $Trial) { Assert (-not ((cmdkey /list) -match '\.Loomis')) 'and the sign-ins with it' }
