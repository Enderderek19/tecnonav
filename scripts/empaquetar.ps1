# Empaqueta el ejecutable portable de TECNO NAV (tarea 4.5). NO compila: toma el release ya hecho.
#
#   .\scripts\empaquetar.ps1                 arma la carpeta y el .zip en D:\TECNONAV-BUILD\entrega
#   .\scripts\empaquetar.ps1 -Exe <ruta>     usa otro tecnonav.exe
#   .\scripts\empaquetar.ps1 -Salida <ruta>  otra carpeta de entrega
#   .\scripts\empaquetar.ps1 -AceptarViejo   sigue aunque el exe sea mas viejo que el codigo fuente
#   .\scripts\empaquetar.ps1 -Tor <ruta>     otra carpeta de Tor (la que deja scripts\traer-tor.ps1)
#
# Sale con codigo 1 si falta el exe o si es mas viejo que el codigo fuente versionado (crates\,
# assets\, Cargo.toml, Cargo.lock) (hay que correr antes: cargo build -p tn-app --release). Nunca borra nada: cada corrida
# crea una carpeta con nombre unico (version, fecha y hora). Contenido de la entrega:
#   tecnonav.exe, tecnonav-aviso.png (icono de los avisos de Windows; 1.15.0), LEEME.txt,
#   LICENCIAS-TERCEROS.txt, SHA256SUMS.txt y la carpeta tor\ (tor.exe,
#   lyrebird.exe, puentes.txt y licencias\, para la ventana privada con Tor; 1.14.0)
# Nunca entran listas de uBO/uAssets (GPL), videos, datos de prueba ni .env: el script revisa el
# contenido final contra esa lista y falla si sobra o falta algo. Sin la carpeta de Tor no
# empaqueta: hay que correr antes .\scripts\traer-tor.ps1.

param(
    [string]$Exe = 'D:\TECNONAV-BUILD\target\release\tecnonav.exe',
    [string]$Salida = 'D:\TECNONAV-BUILD\entrega',
    [string]$Tor = 'D:\TECNONAV-BUILD\tor\16.0.3\entrega',
    [switch]$AceptarViejo
)

$ErrorActionPreference = 'Stop'
$raiz = Split-Path -Parent $PSScriptRoot
Set-Location $raiz

function Stop-Empaque {
    param([string]$Mensaje)
    Write-Host "FALLA: $Mensaje"
    exit 1
}

# UTF-8 con marca de orden de bytes: el Bloc de notas de Windows 10 lo necesita para ver los acentos.
$utf8 = New-Object System.Text.UTF8Encoding($true)
function Write-Texto {
    param([string]$Ruta, [string]$Texto)
    [System.IO.File]::WriteAllText($Ruta, ($Texto -replace "`r?`n", "`r`n"), $utf8)
}

# --- 1. El ejecutable existe y es reciente -----------------------------------------------------
if (-not (Test-Path -LiteralPath $Exe)) {
    Stop-Empaque "no existe $Exe. Compile antes con: cargo build -p tn-app --release"
}
$exeInfo = Get-Item -LiteralPath $Exe
# Se compara con la fecha de los archivos fuente versionados, no con la del commit: compilar y
# despues hacer commit no deja el exe viejo (cargo no vuelve a enlazar si nada cambio).
$fuentes = git -C $raiz ls-files -- crates assets Cargo.toml Cargo.lock |
    ForEach-Object { Join-Path $raiz $_ } |
    Where-Object { Test-Path -LiteralPath $_ }
$masNuevo = $fuentes | ForEach-Object { (Get-Item -LiteralPath $_).LastWriteTimeUtc } |
    Sort-Object -Descending | Select-Object -First 1
if ($masNuevo) {
    $fechaCommit = $masNuevo
    if ($exeInfo.LastWriteTimeUtc -lt $fechaCommit) {
        $msg = "tecnonav.exe ($($exeInfo.LastWriteTime)) es mas viejo que el ultimo cambio de codigo ($($fechaCommit.ToLocalTime())). Compile de nuevo con: cargo build -p tn-app --release"
        if ($AceptarViejo) { Write-Host "AVISO: $msg (se sigue por -AceptarViejo)" }
        else { Stop-Empaque $msg }
    }
}
# Tor para la ventana privada con Tor: lo baja y verifica traer-tor.ps1 (no esta en el repo).
foreach ($f in 'tor.exe', 'lyrebird.exe', 'puentes.txt', 'licencias\GPL-3.0.txt', 'licencias\FUENTE.txt') {
    if (-not (Test-Path -LiteralPath (Join-Path $Tor $f))) {
        Stop-Empaque "falta $f en $Tor. Corra antes: .\scripts\traer-tor.ps1"
    }
}
$sucio = git status --porcelain -- crates Cargo.toml Cargo.lock
if ($sucio) {
    Write-Host 'AVISO: hay cambios de codigo sin commit; el exe puede no corresponder a ellos.'
}

# --- 2. Version, nombre unico de la carpeta ------------------------------------------------------
$cargo = Get-Content -Raw -LiteralPath (Join-Path $raiz 'Cargo.toml')
if ($cargo -notmatch '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
    Stop-Empaque 'no se encontro la version en Cargo.toml'
}
$version = $Matches[1]
$stamp = Get-Date -Format 'yyyy-MM-dd_HHmm'
$nombre = "TecnoNav-$version-$stamp"
$carpeta = Join-Path $Salida $nombre
$n = 2
while (Test-Path -LiteralPath $carpeta) {
    $carpeta = Join-Path $Salida "$nombre-$n"
    $n++
}
$nombre = Split-Path -Leaf $carpeta
New-Item -ItemType Directory -Force -Path $carpeta | Out-Null
Copy-Item -LiteralPath $Exe -Destination (Join-Path $carpeta 'tecnonav.exe')
Copy-Item -LiteralPath (Join-Path $raiz 'assets\icono\windows\tecnonav-256.png') -Destination (Join-Path $carpeta 'tecnonav-aviso.png')
Copy-Item -LiteralPath $Tor -Destination (Join-Path $carpeta 'tor') -Recurse
$torVersion = ((Get-Content -LiteralPath (Join-Path $Tor 'licencias\FUENTE.txt') -Encoding UTF8 -TotalCount 1) -replace '^\W+', '').Trim()

# --- 3. LICENCIAS-TERCEROS.txt desde cargo metadata -------------------------------------------
# Solo entran los crates que llegan a tn-app por dependencias normales (no de desarrollo ni de
# compilacion) para x86_64-pc-windows-msvc.
Write-Host '== cargo metadata (no compila)'
$json = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { Stop-Empaque 'cargo metadata fallo' }
$meta = ($json -join "`n") | ConvertFrom-Json
$paquetes = @{}
foreach ($p in $meta.packages) { $paquetes[$p.id] = $p }
$nodos = @{}
foreach ($nodo in $meta.resolve.nodes) { $nodos[$nodo.id] = $nodo }
$raizId = ($meta.packages | Where-Object { $_.name -eq 'tn-app' } | Select-Object -First 1).id
$visto = New-Object System.Collections.Generic.HashSet[string]
$pila = New-Object System.Collections.Generic.Stack[string]
$pila.Push($raizId)
while ($pila.Count -gt 0) {
    $id = $pila.Pop()
    if (-not $visto.Add($id)) { continue }
    foreach ($dep in $nodos[$id].deps) {
        # kind $null = dependencia normal; 'build' y 'dev' no van en el ejecutable.
        $normal = $dep.dep_kinds | Where-Object { $null -eq $_.kind }
        if ($normal) { $pila.Push($dep.pkg) }
    }
}
$terceros = $visto | ForEach-Object { $paquetes[$_] } |
    Where-Object { $null -ne $_.source } |
    Sort-Object name, version

$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine('TECNO NAV · Licencias de terceros')
[void]$sb.AppendLine("Version $version. Generado el $(Get-Date -Format 'yyyy-MM-dd') por scripts\empaquetar.ps1.")
[void]$sb.AppendLine('')
[void]$sb.AppendLine('TECNO NAV es un desarrollo de TECNOSOFTT. Este archivo lista el software de terceros que')
[void]$sb.AppendLine('entra en tecnonav.exe, el motor de paginas que usa el sistema y las listas que se descargan.')
[void]$sb.AppendLine('')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('1. Bibliotecas de Rust dentro de tecnonav.exe')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine("Total: $($terceros.Count) bibliotecas (dependencias normales para x86_64-pc-windows-msvc).")
[void]$sb.AppendLine('Cada una se usa segun los terminos de su licencia. El texto completo de cada licencia')
[void]$sb.AppendLine('esta en el repositorio de la biblioteca (enlace abajo) y en crates.io.')
[void]$sb.AppendLine('adblock (motor de bloqueo de Brave) va bajo MPL-2.0 y se usa sin modificar.')
[void]$sb.AppendLine('')
foreach ($p in $terceros) {
    $lic = if ($p.license) { $p.license } elseif ($p.license_file) { "ver archivo $($p.license_file)" } else { 'SIN LICENCIA DECLARADA' }
    $repo = if ($p.repository) { $p.repository } elseif ($p.homepage) { $p.homepage } else { "https://crates.io/crates/$($p.name)" }
    [void]$sb.AppendLine("$($p.name) $($p.version)")
    [void]$sb.AppendLine("    Licencia:    $lic")
    [void]$sb.AppendLine("    Repositorio: $repo")
}
[void]$sb.AppendLine('')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('2. Motor de paginas: Microsoft Edge WebView2 Runtime')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('TECNO NAV muestra las paginas con el runtime WebView2 de Microsoft. Ese runtime NO se')
[void]$sb.AppendLine('incluye ni se redistribuye con TECNO NAV: se usa el que ya esta instalado en el sistema.')
[void]$sb.AppendLine('Es software de Microsoft Corporation bajo sus propios terminos de licencia')
[void]$sb.AppendLine('(https://developer.microsoft.com/microsoft-edge/webview2/) y se actualiza por su cuenta.')
[void]$sb.AppendLine('')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('3. Listas de filtros (se descargan al usar el navegador; NO vienen en esta entrega)')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('El escudo descarga estas listas por HTTPS y guarda una copia local en')
[void]$sb.AppendLine('%LOCALAPPDATA%\TecnoNav. TECNO NAV no las modifica ni las redistribuye. Licencias segun')
[void]$sb.AppendLine('lo que declara cada proyecto; revisarlas antes de una version comercial:')
[void]$sb.AppendLine('')
# Los nombres y direcciones salen de crates\tn-shield\src\lists.rs (default_lists).
[void]$sb.AppendLine('EasyList, EasyPrivacy        https://easylist.to/                          GPL-3.0-o-posterior y CC BY-SA 3.0 (doble licencia, segun el proyecto EasyList)')
[void]$sb.AppendLine('EasyList Spanish             https://easylist-downloads.adblockplus.org/   GPL-3.0-o-posterior y CC BY-SA 3.0 (doble licencia, segun el proyecto EasyList)')
[void]$sb.AppendLine('URLhaus (malware)            https://malware-filter.gitlab.io/malware-filter/   proyecto malware-filter; datos de URLhaus (abuse.ch), publicados como CC0')
[void]$sb.AppendLine('Phishing (malware-filter)    https://malware-filter.gitlab.io/malware-filter/   proyecto malware-filter; licencia del repositorio y de sus fuentes por verificar')
[void]$sb.AppendLine('uBlock filters, Privacy,     https://ublockorigin.github.io/uAssets/       GPL-3.0 (proyecto uAssets de uBlock Origin)')
[void]$sb.AppendLine('Quick fixes y Unbreak')
[void]$sb.AppendLine('Recursos de uBlock Origin   https://github.com/gorhill/uBlock             GPL-3.0 (scriptlets y redirecciones de la version fijada en recursos_manifiesto.rs)')
[void]$sb.AppendLine('')
[void]$sb.AppendLine('Las listas de uBlock Origin / uAssets (GPL) NO se usan ni se incluyen.')
[void]$sb.AppendLine('')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('4. Tipografias dentro de tecnonav.exe: IBM Plex Sans e IBM Plex Mono')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('Las paginas internas usan IBM Plex Sans SemiBold e IBM Plex Mono Medium, de IBM, bajo la')
[void]$sb.AppendLine('SIL Open Font License 1.1. Aviso y texto completo de la licencia:')
[void]$sb.AppendLine('')
[void]$sb.AppendLine([IO.File]::ReadAllText((Join-Path $raiz 'assets\fonts\IBM-Plex-LICENSE.txt')))
[void]$sb.AppendLine('')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine('5. Tor y lyrebird (carpeta tor, solo para la ventana privada con Tor)')
[void]$sb.AppendLine('=======================================================================')
[void]$sb.AppendLine("$torVersion.")
[void]$sb.AppendLine('tor.exe y lyrebird.exe son los del Tor Expert Bundle oficial de The Tor Project, sin cambios.')
[void]$sb.AppendLine('Son programas aparte: TECNO NAV los arranca solo mientras hay una ventana privada con Tor.')
[void]$sb.AppendLine('Esta compilacion de tor.exe se distribuye bajo la GNU General Public License, version 3;')
[void]$sb.AppendLine('lyrebird bajo BSD de 3 clausulas. Textos completos, avisos de OpenSSL, libevent y zlib, y')
[void]$sb.AppendLine('como obtener el codigo fuente: carpeta tor\licencias (empiece por FUENTE.txt).')
Write-Texto (Join-Path $carpeta 'LICENCIAS-TERCEROS.txt') $sb.ToString()
Write-Host "   $($terceros.Count) bibliotecas listadas"
$sinLic = @($terceros | Where-Object { -not $_.license -and -not $_.license_file })
if ($sinLic.Count -gt 0) { Write-Host "AVISO: sin licencia declarada: $(($sinLic | ForEach-Object { $_.name }) -join ', ')" }

# --- 4. LEEME.txt ----------------------------------------------------------------------------------
$leeme = @"
TECNO NAV $version
Un desarrollo de TECNOSOFTT, Baranoa, Atlántico.

TECNO NAV es un navegador para Windows, liviano y simple, con bloqueador de anuncios,
protección contra sitios peligrosos y perfiles aislados.

REQUISITOS
- Windows 10 u 11 de 64 bits.
- El runtime WebView2 de Microsoft (Evergreen), que es el motor que muestra las páginas.
  Viene incluido en Windows 11 y casi siempre ya está en Windows 10 (lo instalan Microsoft
  Edge y Office). Si falta, TECNO NAV no puede abrir páginas. Instálelo así:
    1. Entre a https://developer.microsoft.com/microsoft-edge/webview2/
    2. Descargue el "Evergreen Bootstrapper" (instalador pequeño) y ejecútelo.
    3. Vuelva a abrir TECNO NAV.
- 8 GB de memoria o más recomendado.

CÓMO INSTALAR
Con instalador: ejecute TecnoNav-<versión>-instalador.exe. Instala para su usuario, sin
permisos de administrador, y crea el acceso en el menú Inicio. Para actualizar, ejecute el
instalador de la versión nueva: sus datos se conservan.
Sin instalador (portable): copie esta carpeta donde prefiera y abra tecnonav.exe.
Si Windows muestra un aviso de SmartScreen porque el programa aún no está firmado, pulse
"Más información" y luego "Ejecutar de todos modos". Esta versión es de uso interno del equipo.

DÓNDE GUARDA SUS DATOS
Todo queda en este equipo, en %LOCALAPPDATA%\TecnoNav (normalmente
C:\Users\<su usuario>\AppData\Local\TecnoNav): historial, marcadores, sesiones, cookies,
ajustes y listas de bloqueo. No hay ningún servidor de TECNOSOFTT que reciba sus datos.

CÓMO DESINSTALAR
1. Cierre TECNO NAV.
2. Si usó el instalador: Configuración de Windows > Aplicaciones > TECNO NAV > Desinstalar.
   Si usó la versión portable: borre la carpeta donde copió el programa.
3. Si quiere borrar también sus datos, borre la carpeta %LOCALAPPDATA%\TecnoNav
   (escríbalo en la barra del Explorador de archivos).

QUÉ SALE DE ESTE EQUIPO
Usted decide qué sale. La primera vez que abre el programa se le muestra esta misma
información y podrá cambiarla después en Ajustes.
- Listas de bloqueo (necesario para el escudo): se descargan EasyList, EasyPrivacy y
  EasyList Spanish (desde easylist.to y easylist-downloads.adblockplus.org), las de
  uBlock Origin con sus recursos (desde ublockorigin.github.io y raw.githubusercontent.com)
  y las listas de malware y phishing de malware-filter (desde malware-filter.gitlab.io). Se descargan
  cuando la copia local tiene más de un día. Solo se baja la lista; no se envía nada suyo.
- Motor de páginas de Microsoft (necesario): WebView2 se comunica por su cuenta con
  Microsoft para actualizarse y recibir su configuración. TECNOSOFTT no lo controla.
- SmartScreen de Microsoft (opcional, apagado): si lo activa, Microsoft recibe la dirección
  de las páginas que abre para compararlas con su lista de sitios fraudulentos.
- Reportes de fallos y estadísticas de uso (opcionales, apagados): hoy ese servicio no
  existe y no se envía nada.

- Avisos de los sitios (opcional, solo si usted permite avisos a un sitio): TECNO NAV se
  conecta al servicio de avisos de Mozilla (el mismo que usa Firefox) para recibirlos, como
  Chrome y Edge con los de Google y Microsoft. Recibe un número aleatorio de este equipo y los
  avisos cifrados; no puede leerlos. Los avisos salen en Windows solo con TECNO NAV instalado con el instalador.

- Ventana privada con Tor (opcional, solo cuando usted la abre con Alt+Shift+N o desde el
  menú): su tráfico sale cifrado por la red Tor. Para entrar, Tor se conecta a los puentes
  oficiales de The Tor Project que vienen en tor\puentes.txt (obfs4 y snowflake; snowflake usa
  un intermediario detrás de una red de distribución de contenido y servidores STUN públicos).
  Los sitios ven la dirección de un relé de Tor, no la suya. Su proveedor de internet ve que
  usa un puente, no qué sitios abre.

VENTANA PRIVADA CON TOR
Alt+Shift+N o el menú > Nueva ventana privada con Tor. Es una ventana privada (al cerrarla se
borra todo lo que navegó en ella) que además oculta su IP a los sitios. Es más lenta y algunos
sitios piden verificación o no abren. El botón del perfil dice cómo va la conexión
(«Tor 40 %», luego «Tor»). Los archivos que descargue sí se quedan. Tor y lyrebird vienen en la
carpeta tor y solo corren mientras esa ventana está abierta.

VERIFICAR LA DESCARGA
SHA256SUMS.txt trae la huella SHA-256 de cada archivo. En PowerShell:
  Get-FileHash .\tecnonav.exe -Algorithm SHA256
Compare el resultado con la línea de tecnonav.exe en SHA256SUMS.txt.

LICENCIAS
LICENCIAS-TERCEROS.txt lista el software de terceros que usa el programa.

SOPORTE
TECNOSOFTT · https://tecnosoftt.com · WhatsApp 301 221 9782.
"@
Write-Texto (Join-Path $carpeta 'LEEME.txt') $leeme

# --- 5. SHA256SUMS.txt ------------------------------------------------------------------------------
$torArchivos = Get-ChildItem -LiteralPath (Join-Path $carpeta 'tor') -Recurse -File |
    ForEach-Object { $_.FullName.Substring($carpeta.Length + 1) } | Sort-Object
$lineas = foreach ($f in @('tecnonav.exe', 'tecnonav-aviso.png', 'LEEME.txt', 'LICENCIAS-TERCEROS.txt') + $torArchivos) {
    $h = (Get-FileHash -LiteralPath (Join-Path $carpeta $f) -Algorithm SHA256).Hash.ToLower()
    "$h *$f"
}
[System.IO.File]::WriteAllText((Join-Path $carpeta 'SHA256SUMS.txt'), (($lineas -join "`r`n") + "`r`n"), (New-Object System.Text.UTF8Encoding($false)))

# --- 6. Revision de contenido: solo los archivos esperados ----------------------------------------
$torRaiz = (Get-Item -LiteralPath $Tor).FullName.TrimEnd('\')
$torEsperados = Get-ChildItem -LiteralPath $torRaiz -Recurse -Force |
    ForEach-Object { 'tor\' + $_.FullName.Substring($torRaiz.Length + 1) }
$esperados = @('tecnonav.exe', 'tecnonav-aviso.png', 'LEEME.txt', 'LICENCIAS-TERCEROS.txt', 'SHA256SUMS.txt', 'tor') + $torEsperados
$presentes = Get-ChildItem -LiteralPath $carpeta -Recurse -Force | ForEach-Object { $_.FullName.Substring($carpeta.Length + 1) }
$extra = @($presentes | Where-Object { $esperados -notcontains $_ })
if ($extra.Count -gt 0) { Stop-Empaque "la entrega tiene archivos no previstos: $($extra -join ', ')" }
if (@($presentes).Count -ne $esperados.Count) { Stop-Empaque 'a la entrega le falta un archivo' }

# --- 7. Zip ------------------------------------------------------------------------------------------
$zip = "$carpeta.zip"
if (Test-Path -LiteralPath $zip) { Stop-Empaque "ya existe $zip" }
Compress-Archive -LiteralPath $carpeta -DestinationPath $zip
$zipInfo = Get-Item -LiteralPath $zip
$zipHash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower()

Write-Host ''
Write-Host "Carpeta: $carpeta"
Write-Host "Zip:     $zip"
Write-Host ('Tamano:  {0:N2} MiB ({1} bytes)' -f ($zipInfo.Length / 1MB), $zipInfo.Length)
Write-Host "SHA-256: $zipHash"
Write-Host ''
Get-Content -LiteralPath (Join-Path $carpeta 'SHA256SUMS.txt')
exit 0
