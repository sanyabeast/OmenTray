# Installs OmenTray and starts it with Windows as administrator, without a UAC prompt.
# Takes omentray.exe next to this script (a downloaded release) or from target\release (your own build).
# Run it again after every build to update.
#   powershell -ExecutionPolicy Bypass -File install.ps1               install or update
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall    remove the task and the program (settings stay)
param([switch]$Uninstall)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$name = 'OmenTray'
$source = Join-Path $PSScriptRoot 'omentray.exe'
if (-not (Test-Path $source)) { $source = Join-Path (Split-Path $PSScriptRoot) 'target\release\omentray.exe' }
# Program Files: only an administrator can replace a program that starts with full rights
$folder = Join-Path $env:ProgramFiles $name
$exe = Join-Path $folder 'omentray.exe'

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) {
    $a = @('-NoProfile', '-NoExit', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"")
    if ($Uninstall) { $a += '-Uninstall' }
    Start-Process (Get-Process -Id $PID).Path -Verb RunAs -ArgumentList $a
    return
}
if (-not $Uninstall -and -not (Test-Path $source)) { throw "$source not found. Build it first: cargo build --release" }

# Ask the running copy to exit by itself, so that it gives the fans back
Add-Type -Namespace OmenTrayInstall -Name Native -MemberDefinition @"
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
"@
$window = [OmenTrayInstall.Native]::FindWindowW('OmenTray', 'OmenTray')
if ($window -ne [IntPtr]::Zero) {
    Write-Host 'Closing the running copy...'
    [void][OmenTrayInstall.Native]::PostMessageW($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) # WM_CLOSE
}
$end = (Get-Date).AddSeconds(15)
while (Get-Process omentray -ErrorAction SilentlyContinue) {
    if ((Get-Date) -gt $end) { throw 'OmenTray did not close. Choose Exit in its tray menu and run this script again.' }
    Start-Sleep -Milliseconds 300
}

if ($Uninstall) {
    Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue | Unregister-ScheduledTask -Confirm:$false
    if (Test-Path $exe) { Remove-Item $exe }
    if ((Test-Path $folder) -and -not (Get-ChildItem $folder -Force)) { Remove-Item $folder }
    Write-Host 'Removed.' -ForegroundColor Green
    return
}

[void](New-Item -ItemType Directory -Force $folder)
Copy-Item $source $exe -Force

$user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$task = @{
    Action    = New-ScheduledTaskAction -Execute $exe
    Trigger   = New-ScheduledTaskTrigger -AtLogOn -User $user
    Principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
    # The defaults would not start it on battery and would stop it after 3 days
    Settings  = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Priority 5
}
[void](Register-ScheduledTask -TaskName $name @task -Force)
Start-ScheduledTask -TaskName $name
Start-Sleep -Seconds 2
if (Get-Process omentray -ErrorAction SilentlyContinue) {
    Write-Host "Done: $exe is running and will start with Windows." -ForegroundColor Green
} else {
    Write-Host 'Installed, but the program did not start.' -ForegroundColor Red
}
