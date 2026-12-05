# Fija los recursos de scriptlets y redirecciones de uBlock Origin a una versión.
#
# Baja de GitHub los archivos que el escudo necesita para la versión pedida, calcula la huella
# SHA-256 de cada uno y reescribe crates\tn-shield\src\recursos_manifiesto.rs. Los archivos se
# borran al terminar: el código de uBlock Origin (GPL-3.0) nunca entra al repositorio. En el
# equipo del usuario el escudo baja los mismos archivos y rechaza el que no coincida.
#
# Uso: .\scripts\ubo-recursos.ps1 -Version 1.77.4
# Después: revisar el diff del manifiesto, correr check.ps1 y anotar la versión en docs/decisiones.md.

param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+$')]
    [string]$Version
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$raiz = Split-Path -Parent $PSScriptRoot
$salida = Join-Path $raiz 'crates\tn-shield\src\recursos_manifiesto.rs'
$base = "https://raw.githubusercontent.com/gorhill/uBlock/$Version/src/"
$tmp = Join-Path ([IO.Path]::GetTempPath()) "tecnonav-ubo-$Version-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null

function Get-Archivo([string]$ruta) {
    $destino = Join-Path $tmp ($ruta -replace '/', '_')
    Invoke-WebRequest -UseBasicParsing -Uri ($base + $ruta) -OutFile $destino
    $destino
}

try {
    # Lista de archivos de la versión.
    $arbol = Invoke-RestMethod -UseBasicParsing -Uri "https://api.github.com/repos/gorhill/uBlock/git/trees/$Version`?recursive=1"
    if ($arbol.truncated) { throw 'el árbol de GitHub vino truncado' }
    $rutas = @($arbol.tree | Where-Object { $_.type -eq 'blob' } | ForEach-Object { $_.path })

    $js = @($rutas | Where-Object { $_ -like 'src/js/resources/*.js' } | Sort-Object)
    if ($js.Count -lt 10) { throw "muy pocos archivos de scriptlets: $($js.Count)" }
    # Módulos de fuera de resources/ que los scriptlets importan (`from '../x.js'`). Si una versión
    # nueva importa otro, el guion se detiene más abajo.
    $externos = 'src/js/arglist-parser.js', 'src/js/jsonpath.js', 'src/js/urlskip.js'
    $js += $externos + 'src/js/redirect-resources.js'

    # Redirecciones: los nombres de redirect-resources.js que existen en web_accessible_resources.
    $mapa = Get-Content -Raw -Encoding UTF8 (Get-Archivo 'js/redirect-resources.js')
    $nombres = [regex]::Matches($mapa, "(?m)^    \[ '([^']+)'") | ForEach-Object { $_.Groups[1].Value }
    $war = @($nombres | Where-Object { $rutas -contains "src/web_accessible_resources/$_" } |
        ForEach-Object { "src/web_accessible_resources/$_" } | Sort-Object -Unique)
    if ($war.Count -lt 10) { throw "muy pocas redirecciones: $($war.Count)" }

    $filas = foreach ($ruta in ($js + $war)) {
        $relativa = $ruta.Substring(4)
        $archivo = Get-Archivo $relativa
        $hash = (Get-FileHash -Algorithm SHA256 $archivo).Hash.ToLowerInvariant()
        if ($ruta -like 'src/js/resources/*') {
            $codigo = Get-Content -Raw -Encoding UTF8 $archivo
            foreach ($m in [regex]::Matches($codigo, "from '\.\./([A-Za-z0-9_-]+\.js)'")) {
                if ($externos -notcontains "src/js/$($m.Groups[1].Value)") {
                    throw "$ruta importa ../$($m.Groups[1].Value), que no está en la lista de externos"
                }
            }
        }
        $bytes = (Get-Item $archivo).Length
        "    (`"$relativa`", `"$hash`", $bytes),"
    }

    $texto = @"
//! Archivos de uBlock Origin $Version que usa el escudo, con su huella SHA-256 y su tamaño.
//!
//! GENERADO por ``scripts\ubo-recursos.ps1 -Version $Version``; no se edita a mano. Solo guarda
//! nombres y huellas: el código de uBlock Origin (GPL-3.0) se baja en el equipo del usuario.

/// Versión de uBlock Origin fijada.
pub(crate) const VERSION: &str = "$Version";

/// Raíz de descarga (solo HTTPS). Cada ruta del manifiesto se pega detrás.
pub(crate) const BASE_URL: &str = "$base";

/// (ruta relativa a ``src/``, SHA-256 en hexadecimal, tamaño en bytes).
pub(crate) const FILES: &[(&str, &str, u64)] = &[
$($filas -join "`n")
];
"@
    [IO.File]::WriteAllText($salida, $texto.Replace("`r`n", "`n") + "`n", (New-Object Text.UTF8Encoding $false))
    "manifiesto: $salida"
    "archivos: $(($js + $war).Count) ($($js.Count) de código, $($war.Count) redirecciones)"
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
