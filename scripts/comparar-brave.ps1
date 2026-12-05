# Compara la memoria y la CPU de TECNO NAV contra Brave con el mismo conjunto de direcciones.
#
# Los dos navegadores se abren fuera de la pantalla, sin quitar el foco y con perfiles nuevos
# dentro de una carpeta de medicion. El perfil real de quien trabaja no se toca: Brave corre
# con su propio --user-data-dir y TECNO NAV con TECNONAV_DATOS (una carpeta por corrida).
#
# Para cada navegador y cada corrida: abre las direcciones, espera a que carguen (-WaitSeconds),
# toma muestras cada 2 s durante -SampleSeconds y lo cierra. Se repite -Runs veces (3 por
# defecto) y se informan mediana, minimo y maximo. Cifras: memoria privada Y conjunto de trabajo
# del arbol, CPU entre muestras, procesos, y el desglose por tipo de proceso (scripts\desglose.ps1).
#
# Salida: informe Markdown y JSON con las mismas cifras en docs\mediciones\.
#
# Escenarios:
#   -Tabs 1 | 6 | 15       cuantas direcciones abrir (lista de 15 sitios publicos en desglose.ps1).
#                          -Urls las reemplaza.
#   -SuspendSeconds N      escribe ajustes.json en la carpeta de datos de prueba de TECNO NAV con
#                          {"version":1,"pestanas":{"suspender_tras_segundos":N}} (5 a 86400).
#   -Minimized             tras la carga minimiza ambas ventanas sin quitar el foco
#                          (SW_SHOWMINNOACTIVE) y espera -MinimizedSettleSeconds antes de muestrear.
#   -BraveNoOcclusion      mide Brave dos veces: con sus valores por defecto y con
#                          --disable-features=CalculateNativeWinOcclusion. Si la CPU sube en el
#                          segundo modo, el reposo de la ventana fuera de pantalla estaba sesgado.
#
# No lo corra mientras otra sesion compila o mide: falsea la CPU.
#
# Ejemplo:
#   .\scripts\comparar-brave.ps1
#   .\scripts\comparar-brave.ps1 -Tabs 15 -WaitSeconds 60 -Runs 3
#   .\scripts\comparar-brave.ps1 -Minimized -BraveNoOcclusion -Runs 1

param(
    [string]$TecnoNav = 'D:\TECNONAV-BUILD\target\release\tecnonav.exe',
    [string]$Brave = '',
    # Direcciones explicitas. Si se omiten, se usan las de -Tabs.
    [string[]]$Urls = @(),
    [ValidateSet(1, 6, 15)] [int]$Tabs = 6,
    [int]$WaitSeconds = 45,
    [int]$SampleSeconds = 20,
    [ValidateRange(1, 20)] [int]$Runs = 3,
    # 0 deja la politica de memoria por defecto de TECNO NAV.
    [int]$SuspendSeconds = 0,
    [switch]$BraveNoOcclusion,
    [switch]$Minimized,
    [int]$MinimizedSettleSeconds = 15,
    # Carpeta de perfiles y datos de prueba. Cada corrida crea una subcarpeta con fecha.
    [string]$WorkDir = 'D:\TECNONAV-BUILD\medicion',
    [string]$ReportDir = (Join-Path $PSScriptRoot '..\docs\mediciones')
)

$ErrorActionPreference = 'Stop'

# Funciones de medicion compartidas (no lanza nada al incluirse con punto).
. (Join-Path $PSScriptRoot 'desglose.ps1')

if (-not (Test-Path $TecnoNav)) { Write-Output "FALLA: no existe $TecnoNav. Compile con: cargo build -p tn-app --release"; exit 1 }
$Brave = Find-Brave $Brave
if (-not $Brave) { Write-Output 'FALLA: no encontre brave.exe; indiquelo con -Brave'; exit 1 }
if ($Urls.Count -eq 0) { $Urls = @(Get-SitiosPrueba $Tabs) }

$stamp = Get-Date -Format 'yyyy-MM-dd_HHmm'
$runDir = Join-Path $WorkDir $stamp
$contexto = Get-ContextoMedicion $TecnoNav $Brave
$quoted = Join-Direcciones $Urls

# Modos de Brave. El segundo solo existe con -BraveNoOcclusion.
$modosBrave = @(@{ Nombre = 'Brave'; SinOclusion = $false })
if ($BraveNoOcclusion) { $modosBrave += @{ Nombre = 'Brave (sin oclusion nativa)'; SinOclusion = $true } }

# Perfiles ya usados: cada corrida parte de una copia, con las listas y componentes descargados.
$plantillaTecno = Initialize-Plantilla -Nombre 'TECNO NAV' -Exe $TecnoNav -Datos `
    -Carpeta (Join-Path $runDir 'plantilla\tecnonav') -Listo $EscudoListo -Espera 120
$plantillasBrave = @{}
foreach ($m in $modosBrave) {
    $pb = Join-Path $runDir ('plantilla\' + ($m.Nombre -replace '[^A-Za-z0-9]+', '-'))
    $plantillasBrave[$m.Nombre] = Initialize-Plantilla -Nombre $m.Nombre -Exe $Brave -Carpeta $pb `
        -Argumentos (Get-ArgumentosBrave $pb @() -SinOclusion:([bool]$m.SinOclusion)) -Espera 60
}

$corridas = [ordered]@{ 'TECNO NAV' = @() }
foreach ($m in $modosBrave) { $corridas[$m.Nombre] = @() }

for ($n = 1; $n -le $Runs; $n++) {
    Write-Host "=== Corrida $n de $Runs ($($Urls.Count) direcciones)"
    $dirCorrida = Join-Path $runDir "corrida$n"

    foreach ($m in $modosBrave) {
        $perfil = Join-Path $dirCorrida ($m.Nombre -replace '[^A-Za-z0-9]+', '-')
        Copy-Plantilla $plantillasBrave[$m.Nombre] $perfil
        Write-Host "== $($m.Nombre): abriendo fuera de pantalla"
        $argBrave = Get-ArgumentosBrave $perfil $Urls -SinOclusion:([bool]$m.SinOclusion)
        $corridas[$m.Nombre] += Invoke-Medicion -Nombre $m.Nombre -Exe $Brave -Argumentos $argBrave `
            -Espera $WaitSeconds -Muestreo $SampleSeconds -Minimizado:$Minimized -EsperaMinimizado $MinimizedSettleSeconds
    }

    # TECNO NAV: datos de prueba nuevos en la carpeta de la corrida (nunca el perfil real).
    $datos = Join-Path $dirCorrida 'tecnonav'
    Copy-Plantilla $plantillaTecno $datos
    if ($SuspendSeconds -gt 0) { Write-AjustesPrueba $datos $SuspendSeconds }
    Write-Host '== TECNO NAV: abriendo fuera de pantalla'
    $corridas['TECNO NAV'] += Invoke-Medicion -Nombre 'TECNO NAV' -Exe $TecnoNav -Argumentos $quoted -Datos $datos `
        -Espera $WaitSeconds -Muestreo $SampleSeconds -Minimizado:$Minimized -EsperaMinimizado $MinimizedSettleSeconds
}

$resumen = @(foreach ($nombre in $corridas.Keys) { Merge-Corridas $nombre $corridas[$nombre] })
$tecno = $resumen | Where-Object { $_.Navegador -eq 'TECNO NAV' } | Select-Object -First 1
$braveBase = $resumen | Where-Object { $_.Navegador -eq 'Brave' } | Select-Object -First 1

function Get-Proporcion($a, $b) {
    if ($null -eq $a -or $null -eq $b -or $b.Mediana -le 0) { return 'n/d' }
    [string][math]::Round(100 * $a.Mediana / $b.Mediana, 0)
}
$ratioPrivada = Get-Proporcion $tecno.PrivadaMB $braveBase.PrivadaMB
$ratioTrabajo = Get-Proporcion $tecno.TrabajoMB $braveBase.TrabajoMB

# ---- Markdown ----

$filas = foreach ($r in @($tecno) + @($resumen | Where-Object { $_.Navegador -ne 'TECNO NAV' })) {
    "| $($r.Navegador) | $(Format-Estadistica $r.Procesos '0') | $(Format-Estadistica $r.PrivadaMB) | $(Format-Estadistica $r.TrabajoMB) | $(Format-Estadistica $r.CpuReposoPct '0.000') |"
}

$tablasTipo = foreach ($r in $resumen) {
    $lineas = foreach ($t in $r.PorTipo) { "| $($t.Tipo) | $($t.N) | $($t.PrivadaMB) | $($t.TrabajoMB) | $($t.CpuMs) |" }
    "### $($r.Navegador)`n`n| Tipo | Procesos | Privada (MB) | Trabajo (MB) | CPU en $SampleSeconds s (ms) |`n|---|---|---|---|---|`n$($lineas -join "`n")`n"
}

$modoVentana = 'a la vista de Windows pero fuera de pantalla'
if ($Minimized) { $modoVentana = "minimizadas tras la carga (espera de $MinimizedSettleSeconds s antes de muestrear)" }
$suspension = 'politica de memoria por defecto (sin ajustes.json de prueba)'
if ($SuspendSeconds -gt 0) { $suspension = "suspender tras $SuspendSeconds s (ajustes.json de prueba)" }
$msedge = 'no'
if ($contexto.MsedgeEnEjecucion) { $msedge = 'si' }

$report = @"
# Medicion contra Brave · $stamp

Guion: ``scripts\comparar-brave.ps1``. Ventanas $modoVentana, 1280x800. Cada corrida usa una copia de un perfil ya usado (listas y componentes descargados, sin páginas visitadas).

- Equipo: $($contexto.Hilos) hilos, $($contexto.RamGB) GB de RAM, Windows $($contexto.Windows)
- Runtime de WebView2: $($contexto.RuntimeWebView2)
- Brave: $($contexto.Brave)
- Commit de TECNO NAV: $($contexto.Commit)
- Tamano de tecnonav.exe: $($contexto.ExeMB) MB ($($contexto.ExeBytes) bytes)
- msedge.exe corriendo durante la medicion: $msedge
- TECNO NAV: $suspension
- Corridas: $Runs (cada cifra es mediana, con minimo y maximo entre parentesis)
- Espera de carga: $WaitSeconds s. Muestreo: $SampleSeconds s, una muestra cada 2 s
- Direcciones ($($Urls.Count)):
$(($Urls | ForEach-Object { "  - $_" }) -join "`n")

| Navegador | Procesos | Memoria privada media (MB) | Conjunto de trabajo medio (MB) | CPU en reposo (% del equipo) |
|---|---|---|---|---|
$($filas -join "`n")

TECNO NAV usa el $ratioPrivada % de la memoria privada y el $ratioTrabajo % del conjunto de trabajo de Brave (medianas).

## Desglose por tipo de proceso (mediana entre corridas)

$($tablasTipo -join "`n")
Notas:

- La memoria privada es compromiso de memoria; el conjunto de trabajo es RAM fisica. Bajar la memoria de una vista oculta o suspenderla baja sobre todo el conjunto de trabajo, no la privada: por eso van las dos.
- La memoria de cada fila es la media de las muestras; el desglose usa la ultima muestra. La CPU es la consumida entre la primera y la ultima muestra.
- TECNO NAV solo da vista a las pestanas que la politica deja vivas; Brave carga todas. La diferencia es el comportamiento real de cada uno, no un ajuste de la prueba.
- Con -BraveNoOcclusion hay una fila de Brave con la deteccion de ventana tapada apagada. Si su CPU es mucho mayor que la de Brave por defecto, la ventana fuera de pantalla favorece a Brave en el reposo y las dos cifras deben informarse juntas.
- Una versión del runtime distinta entre informes puede explicar una diferencia que no es del codigo.
"@

# ---- JSON con las mismas cifras ----

function ConvertTo-Cifra($e) {
    if ($null -eq $e) { return $null }
    [ordered]@{ mediana = $e.Mediana; min = $e.Min; max = $e.Max }
}
$navegadoresJson = @(foreach ($r in $resumen) {
    [ordered]@{
        nombre       = $r.Navegador
        corridas     = $r.Corridas
        procesos     = ConvertTo-Cifra $r.Procesos
        privadaMB    = ConvertTo-Cifra $r.PrivadaMB
        privadaMaxMB = ConvertTo-Cifra $r.PrivadaMaxMB
        trabajoMB    = ConvertTo-Cifra $r.TrabajoMB
        cpuReposoPct = ConvertTo-Cifra $r.CpuReposoPct
        ventanaMs    = ConvertTo-Cifra $r.VentanaMs
        porTipo      = @($r.PorTipo | ForEach-Object {
            [ordered]@{ tipo = $_.Tipo; n = $_.N; privadaMB = $_.PrivadaMB; trabajoMB = $_.TrabajoMB; cpuMs = $_.CpuMs }
        })
    }
})
$json = [ordered]@{
    esquema    = 1
    fecha      = (Get-Date).ToString('s')
    escenario  = [ordered]@{
        direcciones     = @($Urls)
        esperaSeg       = $WaitSeconds
        muestreoSeg     = $SampleSeconds
        corridas        = $Runs
        suspenderSeg    = $SuspendSeconds
        minimizado      = [bool]$Minimized
        braveSinOclusion = [bool]$BraveNoOcclusion
    }
    contexto   = [ordered]@{
        runtimeWebView2   = $contexto.RuntimeWebView2
        brave             = $contexto.Brave
        commit            = $contexto.Commit
        exeBytes          = $contexto.ExeBytes
        msedgeEnEjecucion = $contexto.MsedgeEnEjecucion
        hilos             = $contexto.Hilos
        ramGB             = $contexto.RamGB
        windows           = $contexto.Windows
    }
    navegadores = $navegadoresJson
    proporcionTecnoNavVsBrave = [ordered]@{ privadaPct = $ratioPrivada; trabajoPct = $ratioTrabajo }
} | ConvertTo-Json -Depth 8

New-Item -ItemType Directory -Force $ReportDir | Out-Null
$base = Join-Path (Resolve-Path $ReportDir) "$stamp-brave"
Set-Content -Path "$base.md" -Value $report -Encoding utf8
[System.IO.File]::WriteAllText("$base.json", $json, (New-Object System.Text.UTF8Encoding($false)))
Write-Output "Informe: $base.md"
Write-Output "JSON:    $base.json"
