# Arma el instalador para compartir: target\installer\Vermar-Setup-<versión>.exe
#
# Uso, desde la raíz del repositorio:
#   powershell -ExecutionPolicy Bypass -File scripts\make-installer.ps1
#
# Necesita Inno Setup 6 (winget install JRSoftware.InnoSetup) y Node.js. La
# versión sale de Cargo.toml.

$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent

$iscc = "$env:LOCALAPPDATA\Programs", ${env:ProgramFiles(x86)}, $env:ProgramFiles |
    ForEach-Object { Join-Path $_ "Inno Setup 6\ISCC.exe" } |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Falta Inno Setup 6: winget install JRSoftware.InnoSetup" }

Push-Location $repo
try {
    cargo build --release -p vermar
    if ($LASTEXITCODE -ne 0) { throw "La compilación falló." }

    # Las librerías del puente, tal como dice package-lock.json.
    Push-Location bridge
    try { npm ci --omit=dev --no-audit --no-fund } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw "No se pudieron bajar las librerías del puente." }

    # Los avisos de las librerías, con las versiones de ahora. Sin ese script
    # (es solo para desarrollo) va el LICENCIAS.txt del repositorio.
    if (Test-Path scripts\make-licenses.py) {
        python scripts\make-licenses.py
        if ($LASTEXITCODE -ne 0) { throw "No se pudo escribir LICENCIAS.txt." }
    }

    & $iscc /Qp scripts\installer.iss
    if ($LASTEXITCODE -ne 0) { throw "No se pudo armar el instalador." }
} finally { Pop-Location }

Get-ChildItem (Join-Path $repo "target\installer\*.exe") | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
