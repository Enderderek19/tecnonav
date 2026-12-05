# Arma el instalador de TECNO NAV con Inno Setup 6. NO compila Rust: usa el release ya hecho.
#
#   .\scripts\instalador.ps1                  corre empaquetar.ps1 y arma el instalador con esa carpeta
#   .\scripts\instalador.ps1 -Origen <ruta>   usa una carpeta ya armada por empaquetar.ps1
#
# Antes: cargo build -p tn-app --release y scripts\check.ps1 en verde.
# Salida: D:\TECNONAV-BUILD\entrega\TecnoNav-<version>-instalador.exe (Inno Setup reemplaza uno
# anterior con el mismo nombre). Al final muestra tamano y SHA-256.
# Requiere Inno Setup 6.7 o mas nuevo (ISCC.exe, imagenes PNG del asistente) instalado por usuario o para todo el equipo.
[CmdletBinding()]
param(
    [string]$Origen = '',
    [string]$Salida = 'D:\TECNONAV-BUILD\entrega'
)
$ErrorActionPreference = 'Stop'
$raiz = Split-Path -Parent $PSScriptRoot

function Stop-Instalador([string]$msg) {
    Write-Host "ERROR: $msg"
    exit 1
}

# --- 1. Inno Setup -----------------------------------------------------------------------------
$iscc = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
if (-not $iscc) { Stop-Instalador 'no se encontro ISCC.exe de Inno Setup 6.' }
# Las imagenes PNG del asistente (con comodin por escala) exigen 6.7 o mas nuevo.
$novedades = Join-Path (Split-Path -Parent $iscc) 'whatsnew.htm'
$menor = [regex]::Matches((Get-Content -LiteralPath $novedades -Raw), 'Inno Setup 6\.(\d+)') |
    ForEach-Object { [int]$_.Groups[1].Value } | Sort-Object -Descending | Select-Object -First 1
if ($menor -lt 7) { Stop-Instalador "Inno Setup 6.$menor es viejo: hace falta 6.7 o mas nuevo." }

# --- 2. Version del workspace ------------------------------------------------------------------
$linea = Select-String -LiteralPath (Join-Path $raiz 'Cargo.toml') -Pattern '^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"' |
    Select-Object -First 1
if (-not $linea) { Stop-Instalador 'no se encontro la version en Cargo.toml.' }
$version = $linea.Matches[0].Groups[1].Value

# --- 3. Carpeta de origen (tecnonav.exe, LICENCIAS-TERCEROS.txt; el LEEME.txt queda solo en la portátil) --------------------
if (-not $Origen) {
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'empaquetar.ps1') -Salida $Salida
    if ($LASTEXITCODE -ne 0) { Stop-Instalador 'empaquetar.ps1 fallo; el instalador no se arma.' }
    $Origen = Get-ChildItem -LiteralPath $Salida -Directory -Filter "TecnoNav-$version-*" |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1 -ExpandProperty FullName
}
foreach ($archivo in 'tecnonav.exe', 'LICENCIAS-TERCEROS.txt', 'tor\tor.exe', 'tor\lyrebird.exe', 'tor\puentes.txt') {
    if (-not (Test-Path -LiteralPath (Join-Path $Origen $archivo))) {
        Stop-Instalador "falta $archivo en $Origen"
    }
}

# --- 4. Compilar el instalador -----------------------------------------------------------------
Write-Host "== Inno Setup: TECNO NAV $version desde $Origen"
& $iscc /Q "/DAppVersion=$version" "/DOrigen=$Origen" "/DSalida=$Salida" (Join-Path $raiz 'instalador\tecnonav.iss')
if ($LASTEXITCODE -ne 0) { Stop-Instalador "ISCC salio con codigo $LASTEXITCODE" }

$exe = Join-Path $Salida "TecnoNav-$version-instalador.exe"
$info = Get-Item -LiteralPath $exe
$hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host ''
Write-Host "Instalador: $exe"
Write-Host ("Tamano:     {0:N2} MiB ({1} bytes)" -f ($info.Length / 1MB), $info.Length)
Write-Host "SHA-256:    $hash"
