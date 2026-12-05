# Publica una versión de TECNO NAV para la actualización automática (1.16.0).
#
#   .\scripts\publicar-version.ps1 -CrearLlave   crea la llave de firma (una sola vez por equipo)
#                                                 y muestra la llave pública para el código.
#   .\scripts\publicar-version.ps1 -LlavePublica muestra la llave pública ya creada.
#   .\scripts\publicar-version.ps1               publica la versión de Cargo.toml:
#     1. Exige el instalador ya armado (.\scripts\instalador.ps1).
#     2. Escribe tecnonav-actualizacion.json (versión, nombre, SHA-256 y tamaño del instalador)
#        y lo firma con ECDSA P-256 (tecnonav-actualizacion.sig, 64 bytes).
#     3. Copia el código público (sin notas internas) al repositorio público y lo sube.
#     4. Crea la versión vX.Y.Z en GitHub con el instalador, el anuncio y su firma.
#   -SoloArmar   hace el paso 2 y deja los archivos en D:\TECNONAV-BUILD\entrega, sin subir nada.
#   -SoloCodigo  hace solo el paso 3 y mueve la etiqueta vX.Y.Z de la versión ya publicada a ese
#                código (arreglo si el paso 3 falló).
#
# La llave privada vive en el almacén de llaves de Windows de la cuenta que la creó (CNG, sin
# exportar): no hay archivo que se pueda copiar ni filtrar. Si se pierde (equipo nuevo, Windows
# reinstalado), las copias instaladas dejan de actualizarse solas hasta instalar a mano una
# versión con la llave nueva (docs/decisiones.md, 2026-12-05).

[CmdletBinding()]
param(
    [switch]$CrearLlave,
    [switch]$LlavePublica,
    [switch]$SoloArmar,
    [switch]$SoloCodigo
)

$ErrorActionPreference = 'Stop'
$raiz = Split-Path -Parent $PSScriptRoot
$nombreLlave = 'TECNOSOFTT-TecnoNav-Actualizaciones'
$repoPublico = 'Enderderek19/tecnonav'
$copiaPublica = 'D:\TECNONAV-BUILD\publico\tecno-nav'
$entrega = 'D:\TECNONAV-BUILD\entrega'
# Lo que no se publica: notas internas y configuración de herramientas.
$fueraDelPublico = @(
    'CLAUDE.md', '.claude', '.mcp.json', 'docs/plan.md', 'docs/decisiones.md',
    'docs/lanzamiento.md', 'docs/auditorias', 'docs/capturas'
)

# Código público de esta versión: la versión publicada siempre tiene su código (MPL-2.0).
# Devuelve el commit del repositorio público con ese código.
function Publicar-Codigo([string]$version, $archivo) {
    Push-Location $raiz
    try {
        if (git status --porcelain --untracked-files=no) { throw 'Hay cambios sin commit en el repositorio privado.' }
        # Código sin versionar en lo que se compila: el código público no tendría lo que lleva el instalador.
        if (git status --porcelain -- crates assets instalador scripts Cargo.toml Cargo.lock) {
            throw 'Hay archivos sin versionar en crates, assets, instalador o scripts.'
        }
        if ($archivo) {
            # Último commit que cambia lo que se compila (los de documentos no obligan a rearmar).
            $commit = [datetime]::Parse((git log -1 --format=%cI HEAD -- crates assets instalador Cargo.toml Cargo.lock))
            if ($archivo.LastWriteTime -lt $commit) { throw "El instalador es anterior al último commit. Ármelo otra vez con .\scripts\instalador.ps1." }
        }
        $temporal = Join-Path 'D:\TECNONAV-BUILD\publico' "arbol-$version"
        if (Test-Path $temporal) { Remove-Item $temporal -Recurse -Force }
        New-Item -ItemType Directory $temporal | Out-Null
        $exclusiones = $fueraDelPublico | ForEach-Object { ":!$_" }
        $tar = Join-Path 'D:\TECNONAV-BUILD\publico' "arbol-$version.tar"
        git archive --format=tar -o $tar HEAD -- . @exclusiones
        if ($LASTEXITCODE -ne 0) { throw 'git archive falló.' }
        # El tar de Windows: el de Git Bash toma «D:» como un equipo remoto y no extrae nada.
        & (Join-Path $env:SystemRoot 'System32\tar.exe') -x -f $tar -C $temporal
        if ($LASTEXITCODE -ne 0) { throw 'No se pudo extraer el código público.' }
        Remove-Item $tar
    } finally { Pop-Location }
    # Un árbol vacío o a medias borraría el código público: se comprueba antes de commitear.
    $cuantos = @(Get-ChildItem $temporal -Recurse -File).Count
    if (-not (Test-Path (Join-Path $temporal 'Cargo.toml')) -or -not (Test-Path (Join-Path $temporal 'crates')) -or $cuantos -lt 100) {
        throw "El código público quedó incompleto ($cuantos archivos); no se sube nada."
    }
    $gitPublico = @('--git-dir', (Join-Path $copiaPublica '.git'), '--work-tree', $temporal)
    git @gitPublico add -A
    if (git @gitPublico status --porcelain) {
        git @gitPublico commit -q -m "TECNO NAV $version" -m 'Código de la versión publicada en GitHub Releases.'
    }
    git @gitPublico push -q origin main
    if ($LASTEXITCODE -ne 0) { throw 'No se pudo subir el código público.' }
    Remove-Item $temporal -Recurse -Force
    (git @gitPublico rev-parse HEAD).Trim()
}

$version = (Select-String -Path (Join-Path $raiz 'Cargo.toml') -Pattern '^version = "(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value

if ($SoloCodigo) {
    $publico = Publicar-Codigo $version $null | Select-Object -Last 1
    gh release view "v$version" --repo $repoPublico *> $null
    if ($LASTEXITCODE -eq 0) {
        # La etiqueta de la versión publicada pasa a apuntar a su código.
        gh api -X PATCH "repos/$repoPublico/git/refs/tags/v$version" -f sha=$publico -F force=true | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "No se pudo mover la etiqueta v$version." }
        "Etiqueta v$version movida a $publico."
    }
    "Código público: https://github.com/$repoPublico/tree/$publico"
    exit 0
}

Add-Type -AssemblyName System.Core
$cng = [System.Security.Cryptography.CngKey]

function Mostrar-LlavePublica($llave) {
    $blob = $llave.Export([System.Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    if ($blob.Length -ne 72) { throw "La llave pública mide $($blob.Length) bytes; se esperaban 72." }
    $lineas = for ($i = 0; $i -lt 72; $i += 12) {
        '    ' + (($blob[$i..($i + 11)] | ForEach-Object { '0x{0:x2}' -f $_ }) -join ', ') + ','
    }
    "Llave pública (crates/tn-app/src/update.rs, UPDATE_KEYS):"
    "&["
    $lineas
    "]"
}

if ($CrearLlave) {
    if ($cng::Exists($nombreLlave)) { throw "La llave $nombreLlave ya existe. Use -LlavePublica." }
    $p = New-Object System.Security.Cryptography.CngKeyCreationParameters
    $p.ExportPolicy = [System.Security.Cryptography.CngExportPolicies]::None
    $p.KeyUsage = [System.Security.Cryptography.CngKeyUsages]::Signing
    $llave = $cng::Create([System.Security.Cryptography.CngAlgorithm]::ECDsaP256, $nombreLlave, $p)
    "Llave creada en el almacén de llaves de Windows de $env:USERNAME, sin exportar."
    Mostrar-LlavePublica $llave
    exit 0
}

if (-not $cng::Exists($nombreLlave)) { throw "No existe la llave $nombreLlave. Créela con -CrearLlave." }
$llave = $cng::Open($nombreLlave)
if ($LlavePublica) { Mostrar-LlavePublica $llave; exit 0 }

$nombre = "TecnoNav-$version-instalador.exe"
$instalador = Join-Path $entrega $nombre
if (-not (Test-Path $instalador)) { throw "Falta $instalador. Corra antes .\scripts\instalador.ps1." }
$archivo = Get-Item $instalador
$sha = (Get-FileHash $instalador -Algorithm SHA256).Hash.ToLowerInvariant()

# El anuncio se firma byte a byte: UTF-8 sin BOM, sin espacios extra.
$anuncio = '{"producto":"tecnonav","version":"' + $version + '","instalador":"' + $nombre +
    '","sha256":"' + $sha + '","bytes":' + $archivo.Length + ',"fecha":"' + (Get-Date -Format 'yyyy-MM-dd') + '"}'
$bytes = (New-Object System.Text.UTF8Encoding($false)).GetBytes($anuncio)
$ecdsa = New-Object System.Security.Cryptography.ECDsaCng($llave)
$ecdsa.HashAlgorithm = [System.Security.Cryptography.CngAlgorithm]::Sha256
$firma = $ecdsa.SignData($bytes)
if ($firma.Length -ne 64) { throw "La firma mide $($firma.Length) bytes; se esperaban 64." }
if (-not $ecdsa.VerifyData($bytes, $firma)) { throw 'La firma recién hecha no se verifica.' }

$rutaAnuncio = Join-Path $entrega 'tecnonav-actualizacion.json'
$rutaFirma = Join-Path $entrega 'tecnonav-actualizacion.sig'
[System.IO.File]::WriteAllBytes($rutaAnuncio, $bytes)
[System.IO.File]::WriteAllBytes($rutaFirma, $firma)
"Anuncio: $anuncio"
"Firma:   $rutaFirma (64 bytes, verificada)"
if ($SoloArmar) { exit 0 }

$publico = Publicar-Codigo $version $archivo | Select-Object -Last 1


$notas = "TECNO NAV $version para Windows 10 y 11 de 64 bits.`n`nInstalador: $nombre`nSHA-256: $sha"
# Primero como borrador con los tres archivos y después pública: nadie ve el anuncio sin el instalador.
gh release create "v$version" $instalador $rutaAnuncio $rutaFirma --repo $repoPublico --title "TECNO NAV $version" --notes $notas --target $publico --draft
if ($LASTEXITCODE -ne 0) { throw 'No se pudo crear la versión en GitHub.' }
gh release edit "v$version" --repo $repoPublico --draft=false --latest
if ($LASTEXITCODE -ne 0) { throw 'La versión quedó como borrador en GitHub; publíquela desde la página.' }
"Publicada: https://github.com/$repoPublico/releases/tag/v$version"
