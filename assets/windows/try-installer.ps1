# Installs the package without questions, starts it, and removes it again.
param([Parameter(Mandatory)] [string] $Installer)
$ErrorActionPreference = "Stop"
$folder = Join-Path $env:LOCALAPPDATA "Programs\Blinkwright"
$quiet = "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"

function Get-UserPath {
    (Get-Item HKCU:\Environment).GetValue("Path", "", "DoNotExpandEnvironmentNames")
}
function Invoke-Setup([string] $Program) {
    (Start-Process $Program $quiet -Wait -PassThru).ExitCode
}
function Assert([bool] $Right, [string] $What) {
    if (-not $Right) { throw "Failed: $What" }
    Write-Output "ok: $What"
}

$before = Get-UserPath
$Installer = Resolve-Path $Installer
Assert ((Invoke-Setup $Installer) -eq 0) "it installs"
& "$folder\blinkwright.exe" --version
Assert ($LASTEXITCODE -eq 0) "the command line starts"
Assert ((Get-UserPath) -like "*;$folder") "its folder is in PATH"

$window = Start-Process "$folder\blinkwright-gui.exe" "--welcome" -PassThru
Start-Sleep 15
Assert (-not $window.HasExited) "the window stays open"
Assert ((Invoke-Setup $Installer) -ne 0) "nothing is replaced while it runs"
Stop-Process $window
$window.WaitForExit()

Assert ((Invoke-Setup $Installer) -eq 0) "it installs over itself"
Assert (([regex]::Matches((Get-UserPath), [regex]::Escape($folder))).Count -eq 1) "PATH has it once"
Assert ((Invoke-Setup "$folder\unins000.exe") -eq 0) "it is removed"
# The program that removes it ends a moment after its first part.
for ($i = 0; (Test-Path $folder) -and $i -lt 20; $i++) { Start-Sleep 1 }
Assert (-not (Test-Path $folder)) "no file is left"
Assert ((Get-UserPath) -eq $before) "PATH is as before"
