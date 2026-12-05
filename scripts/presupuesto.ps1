# Presupuesto de rendimiento: mide TECNO NAV y lo compara contra la linea base versionada.
#
#   -Rapido           sin Brave; escenarios arranque, 6 pestanas y reposo; una corrida (un escenario
#                     que falla se completa a tres y se compara su mediana). Para
#                     cambios que tocan tn-webview, tn-shield, tn-tabs, tn-shell, el cableado de
#                     tn-app o las dependencias. Es el modo por defecto.
#   -Completo         todos los escenarios (arranque, 1, 6, 6s, 15, reposo, minimizado, cierre,
#                     video, video-oculto, video-min y giro), con Brave donde sirve de referencia,
#                     tres corridas con mediana. Cierres de etapa y antes de repartir un ejecutable.
#   -FijarLineaBase   escribe docs\mediciones\linea-base.json con la mediana de tres corridas.
#                     Mide los escenarios del modo elegido (-Rapido o -Completo). SOLO TRAS PUERTA.
#
# Tolerancias (docs\rendimiento.md):
#   memoria privada y conjunto de trabajo +5 %; CPU +0,05 puntos del equipo; procesos +1;
#   tiempo hasta ventana +10 % o +30 ms, lo que sea mayor (se sondea cada 25 ms); tamano de tecnonav.exe +10 %;
#   tecnonav.exe: 20 ms de CPU o menos en 20 s en reposo (limite absoluto).
# Limites absolutos de los escenarios nuevos (se evaluan aunque el escenario no tenga linea base):
#   en todos: 0 avisos de proceso caido en el registro y 0 procesos forzados al cerrar;
#   'cierre' (6 pestanas, sin muestreo): tiempo hasta arbol vacio no mayor que el mayor entre
#     base +20 % y base +250 ms; el tiempo de tecnonav.exe solo se informa;
#   'video' (pagina local con un video VP9 de 1080p, en silencio), 'video-oculto' (con una pestana
#     nueva encima) y 'video-min' (ventana minimizada): ademas de las tolerancias normales, el
#     titulo de la ventana antes de ocultar o minimizar debe empezar por 'video reproduciendo'
#     (si no, aviso: el video no arranco y la cifra no sirve);
#   'giro' (una pestana cuya carga nunca termina, contra un puerto local que acepta y no responde):
#     tecnonav.exe 400 ms de CPU o menos en 20 s (costo del indicador de carga; el criterio del
#     lote 0 es no atacar R2 mientras quede bajo 400).
# El video (Big Buck Bunny, Blender Foundation, CC BY 3.0) se baja a la carpeta de trabajo y se
# verifica su SHA-256; nunca va al repositorio.
# Si la version del runtime de WebView2 no coincide con la de la linea base, avisa y no falla por
# memoria (se mide de nuevo antes de comparar).
#
# Sale con 1 si algo supera la tolerancia, 0 si todo cumple o si aun no hay linea base, y 2 si se
# niega a correr (hay un cargo, un rustc o un tecnonav.exe en marcha: la medicion se falsearia).
# Las ventanas se abren fuera de pantalla y sin quitar el foco; TECNONAV_DATOS apunta a carpetas
# de prueba, nunca al perfil real.

param(
    [switch]$Rapido,
    [switch]$Completo,
    [switch]$FijarLineaBase,
    [string]$TecnoNav = 'D:\TECNONAV-BUILD\target\release\tecnonav.exe',
    [string]$Brave = '',
    [string]$LineaBase = (Join-Path $PSScriptRoot '..\docs\mediciones\linea-base.json'),
    [string]$WorkDir = 'D:\TECNONAV-BUILD\medicion'
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'desglose.ps1')

if ($Completo) { $Rapido = $false } else { $Rapido = $true }
$existeBase = Test-Path $LineaBase
if (-not $existeBase -and -not $FijarLineaBase) {
    Write-Output "No existe la linea base ($LineaBase). Nada que comparar."
    Write-Output 'Fijela con: .\scripts\presupuesto.ps1 -FijarLineaBase  (requiere PUERTA Presupuesto).'
    exit 0
}

$ocupados = @(Get-Process -Name cargo, rustc, tecnonav -ErrorAction SilentlyContinue)
if ($ocupados.Count -gt 0) {
    $nombres = ($ocupados | ForEach-Object { $_.ProcessName } | Sort-Object -Unique) -join ', '
    Write-Output "NO CORRE: hay procesos en marcha ($nombres). Medir ahora falsearia la CPU y la memoria. Espere a que terminen."
    exit 2
}
if (-not (Test-Path $TecnoNav)) { Write-Output "FALLA: no existe $TecnoNav. Compile con: cargo build -p tn-app --release"; exit 1 }

$conBrave = $false
if ($Completo) {
    $Brave = Find-Brave $Brave
    if ($Brave) { $conBrave = $true } else { Write-Warning 'No encontre brave.exe: se mide sin referencia de Brave.' }
}
$corridas = 1
if ($Completo -or $FijarLineaBase) { $corridas = 3 }

# Escenarios. Sitios: los mismos de comparar-brave.ps1 (lista publica); 'arranque' no abre direcciones.
# Url (opcional): direccion fija que reemplaza a los sitios ('@video' = la pagina de video local).
# Ocultar (opcional): tras la espera abre una pestana nueva encima de la pagina.
$definiciones = [ordered]@{
    'arranque'   = @{ Tabs = 0;  Espera = 10;  Muestreo = 0;  Suspender = 0;  Minimizado = $false; Brave = $false }
    '1'          = @{ Tabs = 1;  Espera = 45;  Muestreo = 20; Suspender = 0;  Minimizado = $false; Brave = $true }
    '6'          = @{ Tabs = 6;  Espera = 45;  Muestreo = 20; Suspender = 0;  Minimizado = $false; Brave = $true }
    '6s'         = @{ Tabs = 6;  Espera = 120; Muestreo = 20; Suspender = 30; Minimizado = $false; Brave = $false }
    '15'         = @{ Tabs = 15; Espera = 60;  Muestreo = 20; Suspender = 0;  Minimizado = $false; Brave = $true }
    'reposo'     = @{ Tabs = 6;  Espera = 105; Muestreo = 20; Suspender = 0;  Minimizado = $false; Brave = $false }
    'minimizado' = @{ Tabs = 6;  Espera = 45;  Muestreo = 20; Suspender = 0;  Minimizado = $true;  Brave = $true }
    'cierre'     = @{ Tabs = 6;  Espera = 45;  Muestreo = 0;  Suspender = 0;  Minimizado = $false; Brave = $false }
    'video'      = @{ Tabs = 1;  Espera = 30;  Muestreo = 20; Suspender = 0;  Minimizado = $false; Brave = $false; Url = '@video' }
    'video-oculto' = @{ Tabs = 1; Espera = 30; Muestreo = 20; Suspender = 0;  Minimizado = $false; Brave = $false; Url = '@video'; Ocultar = $true }
    'video-min'  = @{ Tabs = 1;  Espera = 30;  Muestreo = 20; Suspender = 0;  Minimizado = $true;  Brave = $false; Url = '@video' }
    'giro'       = @{ Tabs = 1;  Espera = 10;  Muestreo = 20; Suspender = 0;  Minimizado = $false; Brave = $false; Url = 'http://127.0.0.1:18556/' }
}
$elegidos = @('arranque', '6', 'reposo')
if ($Completo) { $elegidos = @($definiciones.Keys) }

$stamp = Get-Date -Format 'yyyy-MM-dd_HHmm'
$contexto = Get-ContextoMedicion $TecnoNav $Brave

function Get-Metricas($m) {
    $v = $null
    if ($m.VentanaMs) { $v = $m.VentanaMs.Mediana }
    [ordered]@{
        procesos    = $m.Procesos.Mediana
        privadaMB   = $m.PrivadaMB.Mediana
        trabajoMB   = $m.TrabajoMB.Mediana
        cpuPct      = $m.CpuReposoPct.Mediana
        cpuPropioMs = $m.CpuPropioMs.Mediana
        ventanaMs   = $v
        cierreMs    = $(if ($m.CierreArbolMs) { $m.CierreArbolMs.Mediana } else { $null })
        cierrePropioMs = $(if ($m.CierrePropioMs) { $m.CierrePropioMs.Mediana } else { $null })
        forzados    = $m.Forzados
        avisosFallo = $m.AvisosFallo
        titulos     = @($m.Titulos)
    }
}

# Pagina de video local para los escenarios 'video*'. Big Buck Bunny (Blender Foundation, CC BY 3.0)
# vive solo en la carpeta de trabajo, nunca en el repositorio. Va en silencio (muted) para no sonar
# en el equipo de quien mide. Devuelve la direccion file:/// de la pagina.
function Initialize-Video([string]$Carpeta) {
    $dir = Join-Path $Carpeta 'video'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $webm = Join-Path $dir 'bbb-1080-vp9.webm'
    $esperado = '3011a3d7dc742d6c0f37194ba8273e6b09b90fe768d5f11386ff140bc6745d52'
    if (-not (Test-Path -LiteralPath $webm)) {
        $local = 'D:\TECNONAV-BUILD\medicion\bbb.webm'
        if (Test-Path -LiteralPath $local) {
            Copy-Item -LiteralPath $local -Destination $webm
        } else {
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            Invoke-WebRequest -UseBasicParsing -Uri 'https://test-videos.co.uk/vids/bigbuckbunny/webm/vp9/1080/Big_Buck_Bunny_1080_10s_5MB.webm' -OutFile $webm
        }
    }
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $webm).Hash.ToLowerInvariant()
    if ($hash -ne $esperado) {
        Remove-Item -LiteralPath $webm -Force -ErrorAction SilentlyContinue
        throw "El video de prueba no coincide con el SHA-256 esperado (tenia $hash)"
    }
    $html = @'
<!doctype html><meta charset="utf-8"><title>video</title><body style="margin:0;background:#000"><video id="v" src="bbb-1080-vp9.webm" autoplay muted loop playsinline style="width:100%"></video><script>document.getElementById('v').addEventListener('playing',()=>{document.title='video reproduciendo'},{once:true});</script>
'@
    $pagina = Join-Path $dir 'video.html'
    [System.IO.File]::WriteAllText($pagina, $html.Trim(), (New-Object System.Text.UTF8Encoding($false)))
    'file:///' + $pagina.Replace('\', '/')
}

# Pagina de video: solo si algun escenario elegido la usa.
$script:urlVideo = $null
if (@($elegidos | Where-Object { $definiciones[$_].Url -eq '@video' }).Count -gt 0) {
    $script:urlVideo = Initialize-Video $WorkDir
}

# Perfiles ya usados: cada corrida parte de una copia, con las listas y componentes descargados.
$plantillaTecno = Initialize-Plantilla -Nombre 'TECNO NAV' -Exe $TecnoNav -Datos `
    -Carpeta (Join-Path $WorkDir "presupuesto\$stamp\plantilla\tecnonav") -Listo $EscudoListo -Espera 120
$plantillaBrave = $null
if ($conBrave) {
    $pb = Join-Path $WorkDir "presupuesto\$stamp\plantilla\brave"
    $plantillaBrave = Initialize-Plantilla -Nombre 'Brave' -Exe $Brave -Carpeta $pb `
        -Argumentos (Get-ArgumentosBrave $pb @()) -Espera 60
}

$ahora = [ordered]@{}
$referencia = [ordered]@{}
$propiasPor = @{}
$bravePor = @{}
$corridasPor = [ordered]@{}

# Corre las corridas $Desde..$Hasta de un escenario y recalcula sus medianas con todas las hechas.
function Invoke-Corridas([string]$clave, [int]$Desde, [int]$Hasta) {
    $d = $definiciones[$clave]
    $propias = @($script:propiasPor[$clave] | Where-Object { $_ })
    $deBrave = @($script:bravePor[$clave] | Where-Object { $_ })
    # 'giro': un puerto local que acepta conexiones (las acepta el sistema) pero nunca responde, asi
    # la pestana queda cargando y se mide el costo del indicador de carga.
    $escucha = $null
    if ($clave -eq 'giro') {
        $escucha = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, 18556)
        $escucha.Start()
    }
    try {
    for ($n = $Desde; $n -le $Hasta; $n++) {
        Write-Host "== Escenario '$clave', corrida $n de $Hasta"
        $dir = Join-Path $WorkDir "presupuesto\$stamp\$clave\corrida$n"
        $datos = Join-Path $dir 'tecnonav'
        Copy-Plantilla $plantillaTecno $datos
        if ($d.Suspender -gt 0) { Write-AjustesPrueba $datos $d.Suspender }
        $urls = @()
        $args1 = ''
        if ($d.Url) {
            $u = $d.Url
            if ($u -eq '@video') { $u = $script:urlVideo }
            $urls = @($u)
            $args1 = Join-Direcciones $urls
        }
        elseif ($d.Tabs -gt 0) { $urls = @(Get-SitiosPrueba $d.Tabs); $args1 = Join-Direcciones $urls }
        if ($conBrave -and $d.Brave) {
            $perfil = Join-Path $dir 'brave'
            Copy-Plantilla $plantillaBrave $perfil
            $deBrave += Invoke-Medicion -Nombre 'Brave' -Exe $Brave -Argumentos (Get-ArgumentosBrave $perfil $urls) `
                -Espera $d.Espera -Muestreo $d.Muestreo -Minimizado:([bool]$d.Minimizado)
        }
        $esperaMin = 30
        if ($d.Ocultar) { $esperaMin = 15 }
        $propias += Invoke-Medicion -Nombre 'TECNO NAV' -Exe $TecnoNav -Argumentos $args1 -Datos $datos `
            -Espera $d.Espera -Muestreo $d.Muestreo -Minimizado:([bool]$d.Minimizado) `
            -OcultarConPestana:([bool]$d.Ocultar) -EsperaMinimizado $esperaMin
    }
    }
    finally {
        if ($escucha) { $escucha.Stop() }
    }
    $script:propiasPor[$clave] = $propias
    $script:bravePor[$clave] = $deBrave
    $script:corridasPor[$clave] = $propias.Count
    $script:ahora[$clave] = Get-Metricas (Merge-Corridas 'TECNO NAV' $propias)
    if ($deBrave.Count -gt 0) { $script:referencia[$clave] = Get-Metricas (Merge-Corridas 'Brave' $deBrave) }
}

foreach ($clave in $elegidos) { Invoke-Corridas $clave 1 $corridas }

# ---------------------------------------------------------------------------------------------
# Fijar la linea base
# ---------------------------------------------------------------------------------------------

function Write-Json($Ruta, $Objeto) {
    $dir = Split-Path -Parent $Ruta
    if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    [System.IO.File]::WriteAllText($Ruta, ($Objeto | ConvertTo-Json -Depth 8), (New-Object System.Text.UTF8Encoding($false)))
}

# Convierte un PSCustomObject leido de JSON en tabla ordenada (para combinar escenarios).
function ConvertTo-Tabla($Objeto) {
    $t = [ordered]@{}
    if ($Objeto) { foreach ($p in $Objeto.PSObject.Properties) { $t[$p.Name] = $p.Value } }
    $t
}

if ($FijarLineaBase) {
    $escenarios = [ordered]@{}
    $refs = [ordered]@{}
    if ($existeBase) {
        $previa = Get-Content -Raw -Path $LineaBase | ConvertFrom-Json
        # Escenarios de otro runtime ya no sirven: se descartan.
        if ($previa.runtime -eq $contexto.RuntimeWebView2) {
            $escenarios = ConvertTo-Tabla $previa.escenarios
            $refs = ConvertTo-Tabla $previa.referenciaBrave
        }
    }
    foreach ($k in $ahora.Keys) { $escenarios[$k] = $ahora[$k] }
    foreach ($k in $referencia.Keys) { $refs[$k] = $referencia[$k] }
    $linea = [ordered]@{
        esquema         = 1
        fecha           = (Get-Date).ToString('s')
        commit          = $contexto.Commit
        runtime         = $contexto.RuntimeWebView2
        brave           = $contexto.Brave
        equipo          = [ordered]@{ hilos = $contexto.Hilos; ramGB = $contexto.RamGB; windows = $contexto.Windows }
        msedgeEnEjecucion = $contexto.MsedgeEnEjecucion
        exeBytes        = $contexto.ExeBytes
        corridas        = $corridas
        escenarios      = $escenarios
        referenciaBrave = $refs
    }
    Write-Json $LineaBase $linea
    Write-Output "Linea base escrita en $LineaBase ($($ahora.Count) escenarios, $corridas corridas, runtime $($contexto.RuntimeWebView2))."
    Write-Output 'Recuerde anotar la decision en docs\decisiones.md (PUERTA Presupuesto).'
    exit 0
}

# ---------------------------------------------------------------------------------------------
# Comparar contra la linea base
# ---------------------------------------------------------------------------------------------

$base = Get-Content -Raw -Path $LineaBase | ConvertFrom-Json
$runtimeDistinto = ($base.runtime -ne $contexto.RuntimeWebView2)
if ($runtimeDistinto) {
    Write-Warning "Linea base de otro runtime (base $($base.runtime), ahora $($contexto.RuntimeWebView2)); se mide de nuevo antes de comparar. No se falla por memoria."
}

$filas = New-Object System.Collections.Generic.List[object]
$fallas = 0

function Add-Fila([string]$Escenario, [string]$Cifra, $Base, $Ahora, [string]$Estado, [string]$Dif) {
    $script:filas.Add([pscustomobject]@{ Escenario = $Escenario; Cifra = $Cifra; LineaBase = $Base; Ahora = $Ahora; Diferencia = $Dif; Estado = $Estado })
    if ($Estado -eq 'FALLA') { $script:fallas++ }
}

function Format-Dif($Base, $Ahora, [string]$Unidad) {
    $d = [math]::Round($Ahora - $Base, 3)
    $txt = if ($d -ge 0) { "+$d" } else { "$d" }
    if ($Base -gt 0 -and $Unidad -ne 'pts') { $txt += ' (' + $(if ($d -ge 0) { '+' } else { '' }) + [math]::Round(100 * ($Ahora - $Base) / $Base, 1) + ' %)' }
    $txt
}

function Compare-LineaBase {
$script:filas = New-Object System.Collections.Generic.List[object]
$script:fallas = 0
foreach ($clave in $ahora.Keys) {
    $a = $ahora[$clave]

    # Limites absolutos: se evaluan aunque el escenario no tenga linea base.
    $avisosFallo = [int]$a.avisosFallo
    Add-Fila $clave 'avisos de proceso caido (tope 0)' 0 $avisosFallo $(if ($avisosFallo -gt 0) { 'FALLA' } else { 'ok' }) (Format-Dif 0 $avisosFallo 'n')
    $forzados = [int]$a.forzados
    Add-Fila $clave 'procesos forzados al cerrar (tope 0)' 0 $forzados $(if ($forzados -gt 0) { 'FALLA' } else { 'ok' }) (Format-Dif 0 $forzados 'n')
    if ($clave -eq 'giro') {
        $est = 'ok'
        if ($a.cpuPropioMs -gt 400) { $est = 'FALLA' }
        Add-Fila $clave 'tecnonav.exe CPU ms/20 s (tope 400)' '-' $a.cpuPropioMs $est '-'
    }
    if ($definiciones[$clave].Url -eq '@video') {
        $malos = @($a.titulos | Where-Object { -not ([string]$_).StartsWith('video reproduciendo') })
        if ($malos.Count -gt 0 -or @($a.titulos).Count -eq 0) {
            $visto = '(sin titulo)'
            if ($malos.Count -gt 0 -and [string]$malos[0]) { $visto = [string]$malos[0] }
            Add-Fila $clave 'video reproduciendo' 'video reproduciendo' $visto 'aviso' 'el video no arranco'
        }
    }

    $b = $base.escenarios.PSObject.Properties[$clave]
    if (-not $b) { Add-Fila $clave '(todas)' 'sin linea base' '-' 'aviso' '-'; continue }
    $b = $b.Value
    $muestreado = ($definiciones[$clave].Muestreo -gt 0)

    Add-Fila $clave 'procesos' $b.procesos $a.procesos $(if ($a.procesos -gt $b.procesos + 1) { 'FALLA' } else { 'ok' }) (Format-Dif $b.procesos $a.procesos 'n')

    foreach ($par in @(@('privadaMB', 'memoria privada MB'), @('trabajoMB', 'conjunto de trabajo MB'))) {
        $est = 'ok'
        if ($runtimeDistinto) { $est = 'aviso' }
        elseif ($a[$par[0]] -gt $b.($par[0]) * 1.05) { $est = 'FALLA' }
        Add-Fila $clave $par[1] $b.($par[0]) $a[$par[0]] $est (Format-Dif $b.($par[0]) $a[$par[0]] 'MB')
    }

    if ($muestreado) {
        $est = 'ok'
        if ($a.cpuPct -gt $b.cpuPct + 0.05) { $est = 'FALLA' }
        Add-Fila $clave 'CPU del arbol (% equipo)' $b.cpuPct $a.cpuPct $est (Format-Dif $b.cpuPct $a.cpuPct 'pts')
        if ($clave -eq 'reposo' -or $clave -eq 'minimizado') {
            $est = 'ok'
            if ($a.cpuPropioMs -gt 20) { $est = 'FALLA' }
            Add-Fila $clave 'tecnonav.exe CPU ms/20 s (tope 20)' $b.cpuPropioMs $a.cpuPropioMs $est (Format-Dif $b.cpuPropioMs $a.cpuPropioMs 'ms')
        }
    }
    if ($clave -eq 'cierre') {
        if ($null -ne $a.cierreMs -and $null -ne $b.cierreMs) {
            $est = 'ok'
            if ($a.cierreMs -gt [math]::Max($b.cierreMs * 1.20, $b.cierreMs + 250)) { $est = 'FALLA' }
            Add-Fila $clave 'cierre hasta arbol vacio ms' $b.cierreMs $a.cierreMs $est (Format-Dif $b.cierreMs $a.cierreMs 'ms')
        }
        if ($null -ne $a.cierrePropioMs) {
            $basePropio = '-'
            $dif = '-'
            if ($null -ne $b.cierrePropioMs) { $basePropio = $b.cierrePropioMs; $dif = Format-Dif $b.cierrePropioMs $a.cierrePropioMs 'ms' }
            Add-Fila $clave 'cierre de tecnonav.exe ms' $basePropio $a.cierrePropioMs 'ok' $dif
        }
    }
    if ($null -ne $a.ventanaMs -and $null -ne $b.ventanaMs) {
        $est = 'ok'
        # Se sondea cada 25 ms: por debajo de 30 ms de diferencia es ruido de la medición.
        if ($a.ventanaMs -gt [math]::Max($b.ventanaMs * 1.10, $b.ventanaMs + 30)) { $est = 'FALLA' }
        Add-Fila $clave 'tiempo hasta ventana ms' $b.ventanaMs $a.ventanaMs $est (Format-Dif $b.ventanaMs $a.ventanaMs 'ms')
    }
}

# Tamano del ejecutable.
if ($base.exeBytes -gt 0 -and $contexto.ExeBytes -gt 0) {
    $est = 'ok'
    if ($contexto.ExeBytes -gt $base.exeBytes * 1.10) { $est = 'FALLA' }
    Add-Fila 'estatico' 'tamano de tecnonav.exe (bytes)' $base.exeBytes $contexto.ExeBytes $est (Format-Dif $base.exeBytes $contexto.ExeBytes 'B')
}
}

Compare-LineaBase

# Una corrida sola tiene mas ruido que la mediana de tres de la linea base (memoria de reposo
# entre 885 y 951 MB con el mismo ejecutable). Un escenario que falla con una corrida se completa
# a tres y se compara su mediana, la misma cifra con que se fijo la base. La tolerancia no cambia.
if ($corridas -eq 1 -and $fallas -gt 0) {
    $repetir = @($filas | Where-Object { $_.Estado -eq 'FALLA' -and $definiciones.Contains($_.Escenario) } |
        ForEach-Object { $_.Escenario } | Select-Object -Unique)
    if ($repetir.Count -gt 0) {
        Write-Host "== Fallan con una corrida: $($repetir -join ', '). Se completan a 3 corridas y se compara la mediana."
        foreach ($clave in $repetir) { Invoke-Corridas $clave 2 3 }
        Compare-LineaBase
    }
}

$detalleCorridas = ($corridasPor.Keys | ForEach-Object { "$_=$($corridasPor[$_])" }) -join ' '
Write-Output "Presupuesto de rendimiento · commit $($contexto.Commit) · runtime $($contexto.RuntimeWebView2) · corridas $detalleCorridas · msedge en marcha: $($contexto.MsedgeEnEjecucion)"
Write-Output (($filas | Format-Table Escenario, Cifra, LineaBase, Ahora, Diferencia, Estado -AutoSize | Out-String -Width 200).TrimEnd())

if ($referencia.Count -gt 0) {
    Write-Output "`nReferencia Brave (misma corrida, solo informativa):"
    foreach ($k in $referencia.Keys) {
        $r = $referencia[$k]
        $pct = 'n/d'
        if ($r.privadaMB -gt 0) { $pct = [string][math]::Round(100 * $ahora[$k].privadaMB / $r.privadaMB, 0) }
        Write-Output "  ${k}: Brave $($r.privadaMB) MB privada, $($r.trabajoMB) MB de trabajo, $($r.cpuPct) % CPU; TECNO NAV usa el $pct % de su memoria privada."
    }
}

if ($fallas -gt 0) {
    Write-Output "`nFALLA: $fallas cifra(s) superan la tolerancia. No cierre el cambio sin explicarlo (o sin PUERTA Presupuesto para mover la linea base)."
    exit 1
}
Write-Output "`nVERDE: todas las cifras dentro de la tolerancia."
exit 0
