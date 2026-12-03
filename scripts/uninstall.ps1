# Desinstala Vermar (lo que puso scripts\install.ps1). También se ejecuta
# desde Configuración > Aplicaciones > Aplicaciones instaladas.
#
# Por defecto conserva tu configuración, scripts e historial
# (%APPDATA%\vermar y %LOCALAPPDATA%\vermar). Para borrarlos también:
#   powershell -ExecutionPolicy Bypass -File uninstall.ps1 -RemoveData

param([switch]$RemoveData)

$dir = Join-Path $env:LOCALAPPDATA "Programs\Vermar"
$target = Join-Path $dir "vermar.exe"

Get-Process vermar -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $target } |
    ForEach-Object { $_ | Stop-Process -Force; $_.WaitForExit(5000) | Out-Null }
Start-Sleep -Milliseconds 500

# Solo quitamos el arranque automático si apunta a la copia instalada.
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$run = (Get-ItemProperty -Path $runKey -Name "Vermar" -ErrorAction SilentlyContinue).Vermar
if ($run -and $run.Trim('"') -eq $target) {
    Remove-ItemProperty -Path $runKey -Name "Vermar"
}

Remove-Item (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Vermar.lnk") -ErrorAction SilentlyContinue
Remove-Item "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Vermar" -Recurse -ErrorAction SilentlyContinue
Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue

if ($RemoveData) {
    Remove-Item (Join-Path $env:APPDATA "vermar") -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item (Join-Path $env:LOCALAPPDATA "vermar") -Recurse -Force -ErrorAction SilentlyContinue
    "Vermar y sus datos fueron eliminados."
} else {
    "Vermar fue desinstalado. Tu configuración, scripts e historial siguen en %APPDATA%\vermar y %LOCALAPPDATA%\vermar."
}
