# Installs SPOOL, opens the app with the printer made of software, and removes everything again.
# Whatever does not end within its time is an error here, because a job that hangs leaves no log behind.
param([Parameter(Mandatory)][string]$System)
$ErrorActionPreference = 'Stop'

$installer = (Get-Item "dist/spool-*-windows-$System.msi").FullName
$folder = "$env:ProgramFiles\SPOOL"
$menu = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs"

# Starts a program, and says with which code it has ended. After the last second it is stopped.
function Invoke-Program([string]$Program, [string]$Arguments, [int]$Seconds) {
    Write-Host "$Program $Arguments"
    $run = Start-Process $Program -PassThru -NoNewWindow -ArgumentList $Arguments
    # Without this the code is gone together with the program.
    $null = $run.Handle
    if (-not $run.WaitForExit($Seconds * 1000)) {
        Stop-Process -Id $run.Id -Force
        return "nothing after $Seconds seconds"
    }
    return $run.ExitCode
}

function Invoke-Installer([string]$What) {
    $log = Join-Path $env:TEMP 'spool-installer.log'
    $end = Invoke-Program 'msiexec.exe' "$What `"$installer`" /qn /norestart /l*v `"$log`"" 300
    if ($end -ne 0) {
        Get-Content $log -Tail 80 | Write-Host
        throw "msiexec $What ended with $end"
    }
}

Invoke-Installer '/i'
$end = Invoke-Program "$folder\spool.exe" '--version' 60
if ($end -ne 0) { throw "the program ended with $end" }
Get-ChildItem $menu -Filter 'SPOOL*' | ForEach-Object { Write-Host "In the start menu: $($_.Name)" }
if (-not (Test-Path "$menu\SPOOL.lnk")) { throw 'it is not in the start menu' }

$try = Start-Process "$folder\spool.exe" -ArgumentList 'try', '--port', '18092' -PassThru
try {
    curl.exe --fail --silent --show-error --max-time 10 --retry 20 --retry-delay 1 --retry-all-errors --output page.html http://127.0.0.1:18092/
    if ($LASTEXITCODE -ne 0) { throw 'the app does not answer' }
    if (-not (Select-String -Path page.html -Pattern '<title>' -Quiet)) { throw 'this is another page' }
    Write-Host 'The app has answered'
}
finally {
    Stop-Process -Id $try.Id -Force
    if (-not $try.WaitForExit(30000)) { Write-Host 'the program is still there after 30 seconds' }
}

Invoke-Installer '/x'
if (Test-Path "$folder\spool.exe") { throw 'it is still there' }
Write-Host "It works on Windows ($System)."
