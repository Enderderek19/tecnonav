# Verificación completa del workspace. Se corre antes de cada commit y al cerrar cada lote.
# Termina con código distinto de cero en la primera falla. Una herramienta ausente cuenta como falla:
# nada se da por verde sin haberse corrido.

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-Step {
    param([string]$Name, [scriptblock]$Command)
    Write-Host "== $Name"
    & $Command
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FALLA: $Name"
        exit 1
    }
}

function Assert-Tool {
    param([string]$Tool, [string]$Install)
    if (-not (Get-Command $Tool -ErrorAction SilentlyContinue)) {
        Write-Host "FALLA: falta $Tool. Instalar con: $Install"
        exit 1
    }
}

# --- Presupuesto estatico de rendimiento (no necesita el navegador; detalle en docs\rendimiento.md) ---

# Rutas de crates\ con barra normal, sin la carpeta de compilacion.
function Get-ArchivosCrates {
    param([string[]]$Extensiones)
    $raiz = (Get-Location).Path
    Get-ChildItem -Path (Join-Path $raiz 'crates') -Recurse -File -ErrorAction SilentlyContinue |
        Where-Object { $Extensiones -contains $_.Extension.ToLowerInvariant() -and $_.FullName -notmatch '[\\/]target[\\/]' } |
        ForEach-Object { [pscustomobject]@{ Ruta = $_.FullName; Relativa = ($_.FullName.Substring($raiz.Length + 1) -replace '\\', '/') } }
}

# Lineas de un archivo que cuentan como codigo: en .rs se omiten los comentarios y el modulo de
# pruebas del final (`#[cfg(test)]` seguido de `mod x {`), donde las pruebas nombran lo prohibido
# para comprobar que se rechaza. En los demas tipos de archivo cuentan todas las lineas.
function Get-LineasCodigo($Archivo) {
    $lineas = @(Get-Content -LiteralPath $Archivo.Ruta)
    $esRust = $Archivo.Ruta.EndsWith('.rs')
    for ($i = 0; $i -lt $lineas.Count; $i++) {
        $l = $lineas[$i]
        if ($esRust) {
            if ($l -match '^\s*#\[cfg\(test\)\]' -and $i + 1 -lt $lineas.Count -and $lineas[$i + 1] -match '^\s*(pub\s+)?mod\s+\w+\s*\{') { break }
            if ($l -match '^\s*//') { continue }
        }
        [pscustomobject]@{ N = $i + 1; Texto = $l }
    }
}

# Banderas del motor que nunca deben aparecer en el codigo (regla 4 y funcion).
function Test-BanderasProhibidas {
    $prohibidas = @(
        '--disable-web-security', '--disable-site-isolation-trials', '--no-sandbox', '--single-process',
        '--renderer-process-limit', '--process-per-site', '--disable-gpu',
        '--disable-background-timer-throttling', '--disable-component-update'
    )
    $hallazgos = @()
    foreach ($f in Get-ArchivosCrates @('.rs', '.toml', '.json', '.html', '.js', '.css', '.txt', '.ps1')) {
        foreach ($l in Get-LineasCodigo $f) {
            foreach ($b in $prohibidas) {
                if ($l.Texto.Contains($b)) { $hallazgos += "$($f.Relativa):$($l.N): $b" }
            }
        }
    }
    if ($hallazgos.Count -gt 0) {
        Write-Host 'FALLA: banderas prohibidas del motor en crates\:'
        $hallazgos | ForEach-Object { Write-Host "  $_" }
        exit 1
    }
    Write-Host "banderas prohibidas: ninguna ($($prohibidas.Count) vigiladas)"
}

# Despertadores: SetTimer(, thread::spawn, thread::Builder, sleep( deben figurar en la tabla
# "Despertadores" de docs\rendimiento.md (primera columna: patron entre comillas invertidas;
# segunda: archivo). Se ignoran comentarios, carpetas tests y el modulo de pruebas al final del archivo.
function Test-Despertadores {
    $doc = Join-Path (Get-Location).Path 'docs\rendimiento.md'
    if (-not (Test-Path $doc)) {
        Write-Host 'AVISO: no existe docs\rendimiento.md; no se comprueban los despertadores.'
        return
    }
    $permitidos = @{}
    $enTabla = $false
    foreach ($linea in Get-Content -LiteralPath $doc) {
        if ($linea -match '^##\s+Despertadores') { $enTabla = $true; continue }
        if ($enTabla -and $linea -match '^##\s') { break }
        if (-not $enTabla -or $linea -notmatch '^\s*\|') { continue }
        $col = $linea.Trim().Trim('|') -split '\|'
        if ($col.Count -lt 2) { continue }
        if (-not ($col[0] -match '`([^`]+)`')) { continue }
        $patron = $Matches[1]
        $archivo = ($col[1].Trim() -replace '`', '' -replace '\\', '/')
        $permitidos["$patron|$archivo"] = $true
    }
    if ($permitidos.Count -eq 0) {
        Write-Host 'AVISO: docs\rendimiento.md no tiene la tabla "Despertadores"; no se comprueban.'
        return
    }
    $patrones = @('SetTimer(', 'thread::spawn', 'thread::Builder', 'sleep(')
    $vistos = @{}
    $nuevos = @()
    foreach ($f in Get-ArchivosCrates @('.rs')) {
        if ($f.Relativa -match '/tests/') { continue }
        foreach ($l in Get-LineasCodigo $f) {
            foreach ($p in $patrones) {
                if (-not $l.Texto.Contains($p)) { continue }
                $clave = "$p|$($f.Relativa)"
                $vistos[$clave] = $true
                if (-not $permitidos.ContainsKey($clave)) { $nuevos += "$($f.Relativa):$($l.N): $p" }
            }
        }
    }
    Write-Host "despertadores encontrados: $($vistos.Count) (permitidos en la tabla: $($permitidos.Count))"
    foreach ($k in ($vistos.Keys | Sort-Object)) { Write-Host "  ok  $k" }
    foreach ($k in ($permitidos.Keys | Where-Object { -not $vistos.ContainsKey($_) } | Sort-Object)) { Write-Host "  AVISO: en la tabla pero ya no aparece: $k" }
    if ($nuevos.Count -gt 0) {
        Write-Host 'FALLA: despertadores que no estan en la tabla "Despertadores" de docs\rendimiento.md:'
        $nuevos | ForEach-Object { Write-Host "  $_" }
        exit 1
    }
}

Write-Host '== banderas prohibidas'
Test-BanderasProhibidas
Write-Host '== despertadores'
Test-Despertadores

Invoke-Step 'fmt' { cargo fmt --all --check }
Invoke-Step 'clippy' { cargo clippy --workspace --all-targets -- -D warnings }
Invoke-Step 'test' { cargo test --workspace }

Assert-Tool 'cargo-audit' 'cargo install cargo-audit --locked'
Invoke-Step 'audit' { cargo audit }

Assert-Tool 'cargo-deny' 'cargo install cargo-deny --locked'
Invoke-Step 'deny' { cargo deny check }

Write-Host 'VERDE: fmt, clippy, test, audit, deny'
