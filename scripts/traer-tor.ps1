# Baja y verifica Tor para la «Ventana privada con Tor» (1.13.0). NO entra al repositorio: deja
# tor.exe y sus licencias en D:\TECNONAV-BUILD\tor\<version>\entrega, de donde los toma
# empaquetar.ps1.
#
#   .\scripts\traer-tor.ps1                 baja, verifica y extrae (si ya esta, solo verifica)
#   .\scripts\traer-tor.ps1 -Destino <ruta> otra carpeta base
#
# Fuente: Tor Expert Bundle oficial de The Tor Project (dist.torproject.org), solo HTTPS, con
# tope de tamano y SHA-256 fijo (el de sha256sums-signed-build.txt de esa version). Si el hash no
# coincide, sale con codigo 1 y no extrae nada. Del paquete se usan tor.exe, lyrebird.exe (los
# puentes obfs4 y snowflake, para redes que bloquean Tor), la lista de puentes oficiales y sus
# textos de licencia. No entran conjure-client.exe (enlaza codigo LGPL) ni geoip.
#
# Licencia: esta compilacion oficial de tor.exe se hace con --enable-gpl, asi que se entrega bajo
# GPL-3.0 (ver docs\decisiones.md, 2026-12-02). Por eso van el texto de la GPL-3.0 y FUENTE.txt.

param(
    [string]$Destino = 'D:\TECNONAV-BUILD\tor'
)

$ErrorActionPreference = 'Stop'
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'

$version = '16.0.3'
$torVersion = '0.4.9.17'
$archivo = "tor-expert-bundle-windows-x86_64-$version.tar.gz"
$url = "https://dist.torproject.org/torbrowser/$version/$archivo"
$sha = 'b70cabe2b93b5b1fd144466e42afaabe7a1a470228912657b3b5776e9cb7a9f1'
$tope = 40MB
$gplUrl = 'https://www.gnu.org/licenses/gpl-3.0.txt'
$gplSha = '3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986'
$fuente = "https://dist.torproject.org/tor-$torVersion.tar.gz"

function Stop-Tor {
    param([string]$Mensaje)
    Write-Host "FALLA: $Mensaje"
    exit 1
}

function Get-Verificado {
    param([string]$Url, [string]$Ruta, [string]$Sha, [long]$Tope)
    if (Test-Path -LiteralPath $Ruta) {
        $h = (Get-FileHash -LiteralPath $Ruta -Algorithm SHA256).Hash.ToLower()
        if ($h -eq $Sha) { return }
        Stop-Tor "$Ruta ya existe y su SHA-256 no coincide ($h). Revise la carpeta a mano."
    }
    if (-not $Url.StartsWith('https://')) { Stop-Tor "solo HTTPS: $Url" }
    $tmp = "$Ruta.parcial"
    if (Test-Path -LiteralPath $tmp) { Stop-Tor "quedo una descarga a medias: $tmp. Borrela a mano y repita." }
    Write-Host "Bajando $Url"
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $Url -OutFile $tmp -UseBasicParsing -MaximumRedirection 0
    $largo = (Get-Item -LiteralPath $tmp).Length
    if ($largo -gt $Tope) { Stop-Tor "la descarga pesa $largo bytes, mas que el tope de $Tope" }
    $h = (Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash.ToLower()
    if ($h -ne $Sha) { Stop-Tor "SHA-256 distinto en $Url`n  esperado $Sha`n  obtenido $h`nLa descarga queda en $tmp para revisarla; no se usa." }
    Move-Item -LiteralPath $tmp -Destination $Ruta
}

$base = Join-Path $Destino $version
$entrega = Join-Path $base 'entrega'
$licencias = Join-Path $entrega 'licencias'
New-Item -ItemType Directory -Force -Path $base | Out-Null

$tgz = Join-Path $base $archivo
Get-Verificado -Url $url -Ruta $tgz -Sha $sha -Tope $tope
Write-Host "Paquete verificado: $archivo ($sha)"

$extraido = Join-Path $base 'extraido'
# Se extrae siempre desde el paquete ya verificado: pisa lo que hubiera en la carpeta.
New-Item -ItemType Directory -Force -Path $extraido | Out-Null
if ($true) {
    $miembros = 'tor/tor.exe', 'tor/pluggable_transports/lyrebird.exe', 'tor/pluggable_transports/pt_config.json',
        'docs/tor.txt', 'docs/openssl.txt', 'docs/libevent.txt', 'docs/zlib.txt', 'docs/lyrebird.txt'
    & "$env:SystemRoot\System32\tar.exe" -xzf $tgz -C $extraido @miembros
    if ($LASTEXITCODE -ne 0) { Stop-Tor "tar no pudo extraer (salida $LASTEXITCODE)" }
}

New-Item -ItemType Directory -Force -Path $licencias | Out-Null
Copy-Item -LiteralPath (Join-Path $extraido 'tor\tor.exe') -Destination (Join-Path $entrega 'tor.exe') -Force
Copy-Item -LiteralPath (Join-Path $extraido 'tor\pluggable_transports\lyrebird.exe') -Destination (Join-Path $entrega 'lyrebird.exe') -Force
# Puentes oficiales del paquete: obfs4 y snowflake, una linea por puente. TECNO NAV valida cada
# linea al leerla (crates\tn-app\src\tor.rs).
$pt = Get-Content -Raw -LiteralPath (Join-Path $extraido 'tor\pluggable_transports\pt_config.json') | ConvertFrom-Json
$puentes = @($pt.bridges.obfs4) + @($pt.bridges.snowflake)
if ($puentes.Count -lt 2) { Stop-Tor 'pt_config.json sin puentes obfs4 ni snowflake' }
[System.IO.File]::WriteAllText((Join-Path $entrega 'puentes.txt'), (($puentes -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding($false)))
foreach ($t in 'tor', 'openssl', 'libevent', 'zlib', 'lyrebird') {
    Copy-Item -LiteralPath (Join-Path $extraido "docs\$t.txt") -Destination (Join-Path $licencias "$t.txt") -Force
}
Get-Verificado -Url $gplUrl -Ruta (Join-Path $licencias 'GPL-3.0.txt') -Sha $gplSha -Tope 200KB

$texto = @"
Tor $torVersion (Tor Expert Bundle $version, The Tor Project)

TECNO NAV usa tor.exe y lyrebird.exe sin cambios para la «Ventana privada con Tor». lyrebird
(puentes obfs4 y snowflake) se publica bajo BSD de 3 cláusulas y sus bibliotecas bajo BSD, MIT
y Apache-2.0, con sus avisos (lyrebird.txt). Esta compilación oficial
de tor.exe se hizo con --enable-gpl, así que se distribuye bajo la GNU General Public License,
versión 3 (GPL-3.0.txt en esta carpeta). Tor en sí se publica bajo la licencia BSD de 3
cláusulas (tor.txt); OpenSSL bajo Apache-2.0 (openssl.txt); libevent bajo BSD (libevent.txt);
zlib bajo la licencia zlib (zlib.txt).

Código fuente correspondiente: $fuente
Paquete binario de origen: $url
SHA-256 del paquete: $sha

Si necesita el código fuente y esa dirección no responde, escriba a TECNOSOFTT:
https://tecnosoftt.com · WhatsApp 301 221 9782.
"@
$utf8 = New-Object System.Text.UTF8Encoding($true)
[System.IO.File]::WriteAllText((Join-Path $licencias 'FUENTE.txt'), ($texto -replace "`r?`n", "`r`n"), $utf8)

$exe = Join-Path $entrega 'tor.exe'
$exeSha = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLower()
Write-Host ''
Write-Host "Listo: $entrega"
Write-Host ('tor.exe       {0} bytes  SHA-256 {1}' -f (Get-Item -LiteralPath $exe).Length, $exeSha)
$ly = Join-Path $entrega 'lyrebird.exe'
Write-Host ('lyrebird.exe  {0} bytes  SHA-256 {1}' -f (Get-Item -LiteralPath $ly).Length, (Get-FileHash -LiteralPath $ly -Algorithm SHA256).Hash.ToLower())
Write-Host ('puentes.txt   {0} puentes' -f $puentes.Count)
Get-ChildItem -LiteralPath $licencias | ForEach-Object { Write-Host "  licencias\$($_.Name)" }
exit 0
