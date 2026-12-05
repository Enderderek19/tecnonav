# Mide las banderas del motor de docs\rendimiento.md una por una contra el motor sin banderas.
# 6 pestañas, suspensión a 30 s, espera de 90 s y muestreo de 20 s; 3 corridas intercaladas por
# configuración, cada una sobre una copia del mismo perfil ya usado. Ventanas fuera de pantalla,
# datos de prueba en D:\TECNONAV-BUILD\medicion (nunca el perfil real). Repetir al cambiar la
# versión mayor del runtime de WebView2. Medir no adopta: adoptar una bandera es PUERTA Bandera.
param([string]$TecnoNav = 'D:\TECNONAV-BUILD\target\release\tecnonav.exe', [int]$Corridas = 3)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'desglose.ps1')

$exe = $TecnoNav
$raiz = "D:\TECNONAV-BUILD\medicion\banderas\$(Get-Date -Format 'yyyy-MM-dd_HHmm')"
$configs = [ordered]@{
    'sin banderas'               = ''
    'SpareRenderer apagado'      = '--disable-features=SpareRendererForSitePerProcess'
    'SimulateMemoryPressure'     = '--enable-features=msWebView2SimulateMemoryPressureWhenInactive'
    'TreatAppSuspend'            = '--enable-features=msWebView2TreatAppSuspendAsDeviceSuspend'
    'CancelInitialNavigation'    = '--enable-features=msWebView2CancelInitialNavigation'
}
$plantilla = Initialize-Plantilla -Nombre 'TECNO NAV' -Exe $exe -Datos -Carpeta "$raiz\plantilla" -Listo $EscudoListo -Espera 120
$sitios = Join-Direcciones (Get-SitiosPrueba 6)
$resultados = @()
# Corridas intercaladas por configuración para repartir el ruido del equipo y de la red.
for ($n = 1; $n -le $Corridas; $n++) {
    foreach ($nombre in $configs.Keys) {
        Write-Host "== $nombre, corrida $n"
        $datos = "$raiz\$($nombre -replace '[^A-Za-z0-9]+','-')\corrida$n"
        Copy-Plantilla $plantilla $datos
        Write-AjustesPrueba $datos 30
        if ($configs[$nombre]) { $env:TECNONAV_MOTOR_ARGS = $configs[$nombre] } else { Remove-Item Env:TECNONAV_MOTOR_ARGS -ErrorAction SilentlyContinue }
        try {
            $r = Invoke-Medicion -Nombre $nombre -Exe $exe -Argumentos $sitios -Datos $datos -Espera 90 -Muestreo 20
        } finally { Remove-Item Env:TECNONAV_MOTOR_ARGS -ErrorAction SilentlyContinue }
        $log = Get-Content "$datos\logs\tecnonav.log" -ErrorAction SilentlyContinue | Select-String 'argumentos del motor' | Select-Object -Last 1
        $renderers = @($r.Detalle | Where-Object Tipo -eq 'renderer').Count
        $resultados += [pscustomobject]@{ Config = $nombre; Corrida = $n; Procesos = $r.Procesos; Renderers = $renderers; PrivadaMB = $r.PrivadaMB; TrabajoMB = $r.TrabajoMB; CpuPct = $r.CpuReposoPct; VentanaMs = $r.VentanaMs; Log = "$log" }
    }
}
$resultados | Export-Csv "$raiz\resultados.csv" -NoTypeInformation -Encoding UTF8
function Med($v) { $s = @($v | Sort-Object); $s[[int][math]::Floor($s.Count / 2)] }
$resultados | Group-Object Config | ForEach-Object {
    [pscustomobject]@{
        Config = $_.Name
        Procesos = Med $_.Group.Procesos
        Renderers = Med $_.Group.Renderers
        PrivadaMB = Med $_.Group.PrivadaMB
        PrivadaRango = "$(($_.Group.PrivadaMB | Measure-Object -Minimum).Minimum)-$(($_.Group.PrivadaMB | Measure-Object -Maximum).Maximum)"
        TrabajoMB = Med $_.Group.TrabajoMB
        TrabajoRango = "$(($_.Group.TrabajoMB | Measure-Object -Minimum).Minimum)-$(($_.Group.TrabajoMB | Measure-Object -Maximum).Maximum)"
        CpuPct = Med $_.Group.CpuPct
        ArgsVistos = ($_.Group.Log | Select-Object -First 1) -replace '.*argumentos del motor: ', ''
    }
} | Format-Table -AutoSize | Out-String -Width 220
"carpeta: $raiz"
