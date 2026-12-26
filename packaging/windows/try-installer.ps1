# Installs SPOOL, opens the app with the printer made of software, and removes everything again.
param([Parameter(Mandatory)][string]$System)
$ErrorActionPreference = 'Stop'

$installer = (Get-Item "dist/spool-*-windows-$System.msi").FullName
$folder = "$env:ProgramFiles\SPOOL"
$menu = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs"

function Invoke-Installer([string]$What) {
    $log = Join-Path $env:TEMP 'spool-installer.log'
    $done = Start-Process msiexec -Wait -PassThru -ArgumentList "$What `"$installer`" /qn /norestart /l*v `"$log`""
    if ($done.ExitCode -ne 0) {
        Get-Content $log -Tail 60
        throw "msiexec $What ended with $($done.ExitCode)"
    }
}

Invoke-Installer '/i'
& "$folder\spool.exe" --version
if ($LASTEXITCODE -ne 0) { throw 'the program does not start' }
Get-ChildItem $menu -Filter 'SPOOL*' | ForEach-Object { $_.Name }
if (-not (Test-Path "$menu\SPOOL.lnk")) { throw 'it is not in the start menu' }

$try = Start-Process "$folder\spool.exe" -ArgumentList 'try', '--port', '18092' -PassThru
try {
    curl.exe --fail --silent --show-error --retry 30 --retry-delay 1 --retry-all-errors --output page.html http://127.0.0.1:18092/
    if ($LASTEXITCODE -ne 0) { throw 'the app does not answer' }
    if (-not (Select-String -Path page.html -Pattern '<title>' -Quiet)) { throw 'this is another page' }
}
finally {
    Stop-Process -Id $try.Id
    $try.WaitForExit()
}

Invoke-Installer '/x'
if (Test-Path "$folder\spool.exe") { throw 'it is still there' }
Write-Output "It works on Windows ($System)."
