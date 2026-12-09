# Tries the installer the way a person does, without the questions: installs it for this
# account, checks what it put where, runs the command it installed, and removes it again.
#
#   pwsh apps/desktop/tests/windows/installer.ps1 <the farloop-…-setup.exe>
#
# It changes the account it runs in: the programs go to %LOCALAPPDATA%\Farloop and that
# folder is put on the account's PATH. Both are taken away again at the end. It is meant
# for a build server; the release workflow runs it before the installer is offered.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'

function Wait-Until([scriptblock]$Condition, [int]$Seconds, [string]$Otherwise) {
    $until = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Condition)) {
        if ((Get-Date) -gt $until) { throw "after $Seconds seconds: $Otherwise" }
        Start-Sleep -Milliseconds 250
    }
}

# Whether this account's own PATH, as the registry holds it, names the folder.
function Test-OnPath([string]$Folder) {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    foreach ($entry in ($path -split ';')) {
        if ($entry.TrimEnd('\') -ieq $Folder.TrimEnd('\')) { return $true }
    }
    return $false
}

$folder = Join-Path $env:LOCALAPPDATA 'Farloop'
$farloop = Join-Path $folder 'farloop.exe'
if (Test-Path $farloop) { throw "Farloop is already installed in $folder" }

# /S: no window and no questions.
$installing = Start-Process -FilePath (Resolve-Path $Setup).Path -ArgumentList '/S' -PassThru -Wait
if ($installing.ExitCode -ne 0) { throw "the installer ended with $($installing.ExitCode)" }
foreach ($name in 'farloop.exe', 'farloop-open.exe', 'farloop-app.exe', 'uninstall.exe') {
    if (-not (Test-Path (Join-Path $folder $name))) { throw "$name is not in $folder" }
}
if (-not (Test-OnPath $folder)) { throw "$folder is not on this account's PATH" }

# The command it installed: its version, then a daemon started by a command, asked and
# stopped. What the daemon keeps goes to a folder of this test's own.
$env:FARLOOP_HOME = Join-Path ([IO.Path]::GetTempPath()) "farloop-installer-test-$PID"
$version = & $farloop --version
if ($LASTEXITCODE -ne 0 -or "$version" -notmatch '^farloop \d+\.\d+\.\d+') { throw "farloop --version said: $version" }
& $farloop set policy local
if ($LASTEXITCODE -ne 0) { throw "farloop set policy ended with $LASTEXITCODE" }
$status = (& $farloop status) -join "`n"
if ($LASTEXITCODE -ne 0 -or $status -notmatch 'is running\.') { throw "farloop status said: $status" }
& $farloop stop
if ($LASTEXITCODE -ne 0) { throw "farloop stop ended with $LASTEXITCODE" }

# Out again. The uninstaller hands over to a copy of itself and returns at once, so the
# test waits for the programs to go.
Start-Process -FilePath (Join-Path $folder 'uninstall.exe') -ArgumentList '/S' -Wait
Wait-Until { -not (Test-Path $farloop) } 60 'farloop.exe is still there after the uninstaller ran'
if (Test-OnPath $folder) { throw "$folder is still on this account's PATH" }
Remove-Item -Recurse -Force $env:FARLOOP_HOME -ErrorAction SilentlyContinue
Write-Host "installer: installed, ran $version, and removed again"
