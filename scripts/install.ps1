# Instala Vermar para tu usuario (no necesita permisos de administrador):
#
#   - copia vermar.exe a %LOCALAPPDATA%\Programs\Vermar, con el puente que corre
#     las extensiones de Raycast (sus librerías se bajan si hay Node.js)
#   - crea el acceso directo en el menú Inicio
#   - lo registra en Configuración > Aplicaciones > Aplicaciones instaladas
#     (desde ahí se desinstala)
#   - lo pone a arrancar con Windows (salvo con -NoAutostart)
#   - lo abre
#
# Uso, desde la raíz del repositorio:
#   powershell -ExecutionPolicy Bypass -File scripts\install.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -NoAutostart
#
# Si no existe target\release\vermar.exe, lo compila primero.

param(
    [string]$Exe = "",
    [switch]$NoAutostart,
    [switch]$NoStart
)

$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
if (-not $Exe) { $Exe = Join-Path $repo "target\release\vermar.exe" }

if (-not (Test-Path $Exe)) {
    "No encontré $Exe; compilando (puede tardar unos minutos)..."
    Push-Location $repo
    try { cargo build --release } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw "La compilación falló." }
}

# Versión: la de Cargo.toml del workspace.
$version = "0.0.0"
$cargo = Get-Content (Join-Path $repo "Cargo.toml") -Raw -ErrorAction SilentlyContinue
if ($cargo -match '(?m)^version\s*=\s*"([^"]+)"') { $version = $Matches[1] }

$dir = Join-Path $env:LOCALAPPDATA "Programs\Vermar"
$target = Join-Path $dir "vermar.exe"
$shortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Vermar.lnk"
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Vermar"
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

# Cerrar la copia instalada si está corriendo (si no, no se puede reemplazar el .exe).
Get-Process vermar -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $target } |
    ForEach-Object { "Cerrando Vermar ($($_.Id))..."; $_ | Stop-Process -Force; $_.WaitForExit(5000) | Out-Null }
Start-Sleep -Milliseconds 500

New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item $Exe $target -Force
Copy-Item (Join-Path $PSScriptRoot "uninstall.ps1") (Join-Path $dir "uninstall.ps1") -Force

# El puente de las extensiones de Raycast. Sin Node.js se copia igual: Vermar
# avisa que hace falta al instalar una extensión.
$bridge = Join-Path $dir "bridge"
New-Item -ItemType Directory -Force (Join-Path $bridge "src") | Out-Null
foreach ($file in "host.js", "install.js", "package.json", "package-lock.json", ".npmrc") {
    Copy-Item (Join-Path $repo "bridge\$file") $bridge -Force
}
Copy-Item (Join-Path $repo "bridge\src\*.js*") (Join-Path $bridge "src") -Force
if (Get-Command npm -ErrorAction SilentlyContinue) {
    Push-Location $bridge
    try { npm install --omit=dev --no-audit --no-fund | Out-Null } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { "No se pudieron bajar las librerías del puente: las extensiones de Raycast no van a abrir." }
}
"Copiado a $dir"

# Acceso directo en el menú Inicio.
$shell = New-Object -ComObject WScript.Shell
$lnk = $shell.CreateShortcut($shortcut)
$lnk.TargetPath = $target
$lnk.WorkingDirectory = $dir
$lnk.Description = "Launcher ligero tipo Raycast"
$lnk.Save()
"Acceso directo: $shortcut"

# Entrada en "Aplicaciones instaladas".
New-Item -Path $uninstallKey -Force | Out-Null
$sizeKb = [int]((Get-ChildItem $dir -Recurse -File | Measure-Object Length -Sum).Sum / 1KB)
$uninstall = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$dir\uninstall.ps1`""
$props = @{
    DisplayName     = "Vermar"
    DisplayVersion  = $version
    DisplayIcon     = $target
    Publisher       = "Vermar"
    InstallLocation = $dir
    UninstallString = $uninstall
}
foreach ($name in $props.Keys) { Set-ItemProperty -Path $uninstallKey -Name $name -Value $props[$name] }
Set-ItemProperty -Path $uninstallKey -Name NoModify -Value 1 -Type DWord
Set-ItemProperty -Path $uninstallKey -Name NoRepair -Value 1 -Type DWord
Set-ItemProperty -Path $uninstallKey -Name EstimatedSize -Value $sizeKb -Type DWord
"Registrado en Aplicaciones instaladas (versión $version)"

if ($NoAutostart) {
    Remove-ItemProperty -Path $runKey -Name "Vermar" -ErrorAction SilentlyContinue
    schtasks /delete /tn "\Vermar\Iniciar Vermar al iniciar sesión" /f 2>$null | Out-Null
} else {
    # Si la tarea del Programador de tareas ya existe (la rápida), no volver a
    # crear la entrada lenta de Run; Vermar mantiene la tarea al día al abrir.
    $hasTask = $false
    try {
        schtasks /query /tn "\Vermar\Iniciar Vermar al iniciar sesión" 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { $hasTask = $true }
    } catch {}
    if (-not $hasTask) {
        Set-ItemProperty -Path $runKey -Name "Vermar" -Value "`"$target`""
    } else {
        Remove-ItemProperty -Path $runKey -Name "Vermar" -ErrorAction SilentlyContinue
    }
    "Arrancará al iniciar sesión (se cambia desde Ajustes)"
}

if (-not $NoStart) {
    Start-Process $target -ArgumentList "--welcome"
    "Vermar está corriendo: búscalo en la bandeja, junto al reloj."
}
