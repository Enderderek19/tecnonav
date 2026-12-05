# Desglose de memoria y CPU por tipo de proceso del arbol de un navegador (TECNO NAV o Brave).
#
# Sirve de dos formas:
#   1) Como guion: lanza el ejecutable fuera de pantalla y sin quitar el foco, espera, toma
#      muestras y lista cada proceso con su tipo, memoria privada, conjunto de trabajo y CPU
#      consumida entre la primera y la ultima muestra. Cierra el navegador al terminar y mide
#      el cierre (ms hasta que sale tecnonav.exe, ms hasta que no queda nadie del arbol y
#      cuantos procesos hubo que matar a la fuerza).
#        .\scripts\desglose.ps1 -Datos D:\TECNONAV-BUILD\datos-prueba -Argumentos '"https://es.wikipedia.org"'
#   2) Como biblioteca: `. .\scripts\desglose.ps1` define las funciones (Invoke-Medicion,
#      Merge-Corridas, Get-ContextoMedicion, ...) sin lanzar nada. Las usan comparar-brave.ps1
#      y presupuesto.ps1.
#
# Tipos que distingue (Win32_Process.CommandLine):
#   propio (tecnonav.exe), navegador (sin --type), renderer, gpu-process, utility:red,
#   utility:almacenamiento (--utility-sub-type), crashpad-handler y otros.
#
# Invoke-Medicion tambien puede ocultar la pagina (-OcultarConPestana: abre una pestana nueva
# con un clic enviado a la ventana, sin mover el cursor ni activarla), registra el titulo de la
# ventana antes de ocultar o minimizar (sirve para saber si una pagina de video arranco) y, si
# recibe -Datos, cuenta en el registro de la prueba los avisos de proceso caido.
#
# Un proceso solo cuenta como hijo si nacio despues que su padre: asi un PID reutilizado por un
# proceso ajeno (por ejemplo vctip.exe de un compilador ya muerto) no entra al arbol.
#
# Pruebas con ventana siempre en segundo plano: la ventana nace fuera de pantalla y sin activarse.
# Quien lance esto debe fijar TECNONAV_DATOS (o pasar -Datos) para no tocar el perfil real.

param(
    [string]$Exe = 'D:\TECNONAV-BUILD\target\release\tecnonav.exe',
    [string]$Argumentos = '',
    # Carpeta de datos de prueba de TECNO NAV (TECNONAV_DATOS). Vacio: usa la del entorno.
    [string]$Datos = '',
    [int]$Espera = 45,
    [int]$Muestreo = 20,
    # Minimiza la ventana (sin quitar el foco) tras la espera.
    [switch]$Minimizado,
    [string]$Salida = ''
)

$ErrorActionPreference = 'Stop'

if (-not ('DesgloseWin32' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class DesgloseWin32 {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct STARTUPINFO {
        public int cb; public string lpReserved, lpDesktop, lpTitle;
        public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2; public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }
    delegate bool EnumProc(IntPtr h, IntPtr l);

    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);

    // Pide cerrar (WM_CLOSE) cada ventana principal visible del proceso. Devuelve cuantas.
    public static int CloseWindows(int pid) {
        int count = 0;
        EnumWindows((h, l) => {
            uint owner;
            GetWindowThreadProcessId(h, out owner);
            if (owner == (uint)pid && IsWindowVisible(h) && GetWindow(h, 4) == IntPtr.Zero) {
                if (PostMessageW(h, 0x0010, IntPtr.Zero, IntPtr.Zero)) { count++; }
            }
            return true;
        }, IntPtr.Zero);
        return count;
    }
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags,
        IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);

    // Borde derecho del escritorio completo (todos los monitores) mas un margen.
    public static int OffscreenX() { return GetSystemMetrics(76) + GetSystemMetrics(78) + 200; }

    // Ventana en (x, 0), 1280x800, sin activarse (SW_SHOWNOACTIVATE). Hereda el entorno del proceso actual.
    public static int StartBackground(string exe, string args, int x) {
        var si = new STARTUPINFO();
        si.cb = Marshal.SizeOf(typeof(STARTUPINFO));
        si.dwFlags = 0x1 | 0x2 | 0x4;
        si.wShowWindow = 4;
        si.dwX = x; si.dwY = 0; si.dwXSize = 1280; si.dwYSize = 800;
        var cmd = new StringBuilder("\"" + exe + "\"" + (string.IsNullOrEmpty(args) ? "" : " " + args));
        PROCESS_INFORMATION pi;
        if (!CreateProcessW(null, cmd, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref si, out pi))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        CloseHandle(pi.hThread); CloseHandle(pi.hProcess);
        return pi.dwProcessId;
    }

    // Primera ventana visible sin propietario de ese proceso (la principal). Cero si no hay.
    public static IntPtr FindMainWindow(int pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows(delegate(IntPtr h, IntPtr l) {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == (uint)pid && IsWindowVisible(h) && GetWindow(h, 4) == IntPtr.Zero) { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    // Clic izquierdo en coordenadas de cliente (x, y): WM_MOUSEMOVE, WM_LBUTTONDOWN y WM_LBUTTONUP
    // enviados a la ventana. No mueve el cursor ni activa la ventana.
    public static void Click(IntPtr h, int x, int y) {
        IntPtr lp = (IntPtr)((y << 16) | (x & 0xFFFF));
        PostMessageW(h, 0x200, IntPtr.Zero, lp);
        PostMessageW(h, 0x201, (IntPtr)1, lp);
        PostMessageW(h, 0x202, IntPtr.Zero, lp);
    }
}
'@
}

# ---------------------------------------------------------------------------------------------
# Arbol de procesos y tipos
# ---------------------------------------------------------------------------------------------

# Filas CIM del arbol que cuelga de $RaizPid, incluida la raiz. Excluye PIDs reutilizados:
# un hijo debe haber nacido despues que su padre.
function Get-ArbolProcesos([int]$RaizPid) {
    $todos = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CommandLine, Name, CreationDate)
    $raiz = $todos | Where-Object { [int]$_.ProcessId -eq $RaizPid } | Select-Object -First 1
    if (-not $raiz) { return @() }
    $porPadre = @{}
    foreach ($p in $todos) {
        $k = [int]$p.ParentProcessId
        if (-not $porPadre.ContainsKey($k)) { $porPadre[$k] = New-Object System.Collections.Generic.List[object] }
        $porPadre[$k].Add($p)
    }
    $salida = New-Object System.Collections.Generic.List[object]
    $vistos = @{}
    $cola = New-Object System.Collections.Generic.Queue[object]
    $vistos[[int]$raiz.ProcessId] = $true
    $cola.Enqueue($raiz)
    while ($cola.Count -gt 0) {
        $actual = $cola.Dequeue()
        $salida.Add($actual)
        $k = [int]$actual.ProcessId
        if (-not $porPadre.ContainsKey($k)) { continue }
        foreach ($h in $porPadre[$k]) {
            $hid = [int]$h.ProcessId
            if ($vistos.ContainsKey($hid)) { continue }
            if ($null -eq $h.CreationDate -or $h.CreationDate -lt $actual.CreationDate) { continue }
            $vistos[$hid] = $true
            $cola.Enqueue($h)
        }
    }
    return $salida.ToArray()
}

# Tipo legible de un proceso del arbol.
function Get-TipoProceso($Fila) {
    $cmd = [string]$Fila.CommandLine
    $nombre = ([string]$Fila.Name).ToLowerInvariant()
    if ($cmd -match '--type=([^\s"]+)') {
        $tipo = $Matches[1]
        if ($tipo -eq 'utility') {
            $sub = ''
            if ($cmd -match '--utility-sub-type=([^\s"]+)') { $sub = ($Matches[1] -split '\.')[-1].ToLowerInvariant() }
            if ($sub -eq 'networkservice') { return 'utility:red' }
            if ($sub -eq 'storageservice') { return 'utility:almacenamiento' }
            if ($sub) { return "utility:$sub" }
            return 'utility'
        }
        return $tipo
    }
    if ($nombre -eq 'tecnonav.exe') { return 'propio' }
    if (@('msedgewebview2.exe', 'brave.exe', 'msedge.exe') -contains $nombre) { return 'navegador' }
    return $nombre
}

# Una muestra del arbol: lista de procesos con tipo, memoria (MB) y CPU acumulada (ms).
function Get-InstantaneaArbol([int]$RaizPid) {
    $filas = @(Get-ArbolProcesos $RaizPid)
    $lista = New-Object System.Collections.Generic.List[object]
    if ($filas.Count -gt 0) {
        $ids = @($filas | ForEach-Object { [int]$_.ProcessId })
        $vivos = @{}
        foreach ($g in @(Get-Process -Id $ids -ErrorAction SilentlyContinue)) { $vivos[[int]$g.Id] = $g }
        foreach ($f in $filas) {
            $g = $vivos[[int]$f.ProcessId]
            if (-not $g) { continue }
            try { $cpu = $g.TotalProcessorTime.TotalMilliseconds } catch { continue }
            $lista.Add([pscustomobject]@{
                Pid       = [int]$f.ProcessId
                Tipo      = Get-TipoProceso $f
                PrivadaMB = $g.PrivateMemorySize64 / 1MB
                TrabajoMB = $g.WorkingSet64 / 1MB
                CpuMs     = $cpu
            })
        }
    }
    [pscustomobject]@{ Ticks = (Get-Date).ToUniversalTime().Ticks; Procesos = $lista.ToArray() }
}

# Cierra el arbol de $RaizPid. Devuelve PropioMs (ms desde el WM_CLOSE hasta que sale la raiz),
# ArbolMs (hasta que no queda nadie del arbol) y Forzados (cuantos hubo que matar). Sin ventana que
# cerrar, PropioMs y ArbolMs son nulos y todo lo que siga vivo cuenta como forzado.
function Stop-Arbol([int]$RaizPid, [int]$EsperaS = 15) {
    $ids = @(Get-ArbolProcesos $RaizPid | ForEach-Object { [int]$_.ProcessId })
    $propioMs = $null
    $arbolMs = $null
    # Cierre normal primero (R15 de la auditoria del 2026-11-24): matar el arbol deja avisos de
    # proceso auxiliar caido en los registros de prueba. Solo se fuerza lo que no salga a tiempo.
    if ((Get-Process -Id $RaizPid -ErrorAction SilentlyContinue) -and [DesgloseWin32]::CloseWindows($RaizPid) -gt 0) {
        $reloj = [System.Diagnostics.Stopwatch]::StartNew()
        while ($reloj.Elapsed.TotalSeconds -lt $EsperaS) {
            if ($null -eq $propioMs -and -not (Get-Process -Id $RaizPid -ErrorAction SilentlyContinue)) {
                $propioMs = [math]::Round($reloj.Elapsed.TotalMilliseconds, 0)
            }
            $vivos = @($ids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
            if ($vivos.Count -eq 0) {
                $arbolMs = [math]::Round($reloj.Elapsed.TotalMilliseconds, 0)
                if ($null -eq $propioMs) { $propioMs = $arbolMs }
                return [pscustomobject]@{ PropioMs = $propioMs; ArbolMs = $arbolMs; Forzados = 0 }
            }
            Start-Sleep -Milliseconds 50
        }
    }
    $forzados = 0
    [array]::Reverse($ids)
    foreach ($id in $ids) {
        if (Get-Process -Id $id -ErrorAction SilentlyContinue) { $forzados++ }
        Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
    }
    [pscustomobject]@{ PropioMs = $propioMs; ArbolMs = $arbolMs; Forzados = $forzados }
}

# Agrupa filas por tipo: cuantos hay, memoria privada, conjunto de trabajo y CPU en el periodo.
function Get-ResumenPorTipo($Filas) {
    @($Filas | Group-Object Tipo | ForEach-Object {
        [pscustomobject]@{
            Tipo      = $_.Name
            N         = $_.Count
            PrivadaMB = [math]::Round(($_.Group | Measure-Object PrivadaMB -Sum).Sum, 1)
            TrabajoMB = [math]::Round(($_.Group | Measure-Object TrabajoMB -Sum).Sum, 1)
            CpuMs     = [math]::Round(($_.Group | Measure-Object CpuMs -Sum).Sum, 0)
        }
    } | Sort-Object PrivadaMB -Descending)
}

# ---------------------------------------------------------------------------------------------
# Medicion de una corrida
# ---------------------------------------------------------------------------------------------

# Lanza $Exe fuera de pantalla, espera $Espera s desde el lanzamiento, toma una muestra y despues
# una cada 2 s durante $Muestreo s (0 = una sola muestra). Cierra el arbol al terminar.
#   VentanaMs: tiempo desde el lanzamiento hasta tener ventana principal (MainWindowHandle).
#   Titulo: titulo de la ventana principal tras la espera (antes de ocultar o minimizar).
#   Con -OcultarConPestana, tras la espera hace clic en el boton "+" de nueva pestana (con una
#   sola pestana y la ventana de 1280 px queda en (306, 19) DIP) y aguarda $EsperaMinimizado s;
#   TituloAntes y TituloDespues dejan ver si la pestana nueva tomo la ventana.
#   Con -Minimizado, tras la espera minimiza la ventana sin activarla (SW_SHOWMINNOACTIVE = 7)
#   y aguarda $EsperaMinimizado s antes de muestrear.
#   Al final cierra el arbol (Stop-Arbol): CierrePropioMs, CierreArbolMs y Forzados. Con -Datos,
#   AvisosFallo cuenta los avisos de proceso caido del registro de esa carpeta.
function Invoke-Medicion {
    param(
        [string]$Nombre,
        [string]$Exe,
        [string]$Argumentos = '',
        [string]$Datos = '',
        [int]$Espera = 45,
        [int]$Muestreo = 20,
        [switch]$Minimizado,
        [switch]$OcultarConPestana,
        [int]$EsperaMinimizado = 15
    )
    $previo = $env:TECNONAV_DATOS
    if ($Datos) { $env:TECNONAV_DATOS = $Datos }
    $reloj = [System.Diagnostics.Stopwatch]::StartNew()
    $raizPid = [DesgloseWin32]::StartBackground($Exe, $Argumentos, [DesgloseWin32]::OffscreenX())
    $resultado = $null
    $cierre = $null
    try {
        # Tiempo hasta ventana visible (tope de 30 s para no esperar de mas).
        $ventanaMs = $null
        while ($reloj.Elapsed.TotalSeconds -lt 30) {
            $g = Get-Process -Id $raizPid -ErrorAction SilentlyContinue
            if (-not $g) { throw "$Nombre termino antes de mostrar ventana" }
            if ($g.MainWindowHandle -ne [IntPtr]::Zero -or $g.MainWindowTitle) {
                $ventanaMs = [math]::Round($reloj.Elapsed.TotalMilliseconds, 0)
                break
            }
            Start-Sleep -Milliseconds 25
        }
        $resto = $Espera - $reloj.Elapsed.TotalSeconds
        if ($resto -gt 0) { Start-Sleep -Milliseconds ([int]($resto * 1000)) }

        # Titulo de la ventana antes de ocultar o minimizar.
        $titulo = $null
        $gt = Get-Process -Id $raizPid -ErrorAction SilentlyContinue
        if ($gt) { $titulo = [string]$gt.MainWindowTitle }
        $tituloAntes = $null
        $tituloDespues = $null

        if ($OcultarConPestana) {
            $tituloAntes = $titulo
            $h = [DesgloseWin32]::FindMainWindow($raizPid)
            if ($h -eq [IntPtr]::Zero) { Write-Warning "${Nombre}: sin ventana principal donde abrir la pestana nueva" }
            else {
                $dpi = [DesgloseWin32]::GetDpiForWindow($h)
                if ($dpi -le 0) { $dpi = 96 }
                [DesgloseWin32]::Click($h, [int][math]::Round(306 * $dpi / 96.0), [int][math]::Round(19 * $dpi / 96.0))
            }
            Start-Sleep -Seconds $EsperaMinimizado
            $gt = Get-Process -Id $raizPid -ErrorAction SilentlyContinue
            if ($gt) { $tituloDespues = [string]$gt.MainWindowTitle }
            if ($tituloAntes -eq $tituloDespues) { Write-Warning "${Nombre}: el titulo no cambio tras el clic en '+'; la pestana nueva pudo no abrirse" }
        }

        if ($Minimizado) {
            $h = [DesgloseWin32]::FindMainWindow($raizPid)
            if ($h -eq [IntPtr]::Zero) { Write-Warning "${Nombre}: sin ventana principal que minimizar" }
            else { [void][DesgloseWin32]::ShowWindow($h, 7) }
            Start-Sleep -Seconds $EsperaMinimizado
        }

        $muestras = New-Object System.Collections.Generic.List[object]
        $primera = Get-InstantaneaArbol $raizPid
        $muestras.Add($primera)
        $rondas = 0
        if ($Muestreo -gt 0) { $rondas = [math]::Max(1, [int]($Muestreo / 2)) }
        for ($i = 0; $i -lt $rondas; $i++) {
            Start-Sleep -Seconds 2
            $muestras.Add((Get-InstantaneaArbol $raizPid))
        }
        $ultima = $muestras[$muestras.Count - 1]
        $ms = ($ultima.Ticks - $primera.Ticks) / 10000.0

        $cpu0 = @{}
        foreach ($p in $primera.Procesos) { $cpu0[$p.Pid] = $p.CpuMs }
        $filas = @(foreach ($p in $ultima.Procesos) {
            $base = 0.0
            if ($cpu0.ContainsKey($p.Pid)) { $base = $cpu0[$p.Pid] }
            [pscustomobject]@{
                Pid       = $p.Pid
                Tipo      = $p.Tipo
                PrivadaMB = $p.PrivadaMB
                TrabajoMB = $p.TrabajoMB
                CpuMs     = [math]::Max(0.0, $p.CpuMs - $base)
            }
        })
        $cpuTotal = ($filas | Measure-Object CpuMs -Sum).Sum
        if ($null -eq $cpuTotal) { $cpuTotal = 0 }
        $cpuPct = 0.0
        if ($ms -gt 0) { $cpuPct = 100 * $cpuTotal / $ms / [Environment]::ProcessorCount }

        $privadas = @($muestras | ForEach-Object { ($_.Procesos | Measure-Object PrivadaMB -Sum).Sum })
        $trabajos = @($muestras | ForEach-Object { ($_.Procesos | Measure-Object TrabajoMB -Sum).Sum })
        $resumen = Get-ResumenPorTipo $filas
        $resultado = [pscustomobject]@{
            Navegador    = $Nombre
            Procesos     = $ultima.Procesos.Count
            PrivadaMB    = [math]::Round(($privadas | Measure-Object -Average).Average, 1)
            PrivadaMaxMB = [math]::Round(($privadas | Measure-Object -Maximum).Maximum, 1)
            TrabajoMB    = [math]::Round(($trabajos | Measure-Object -Average).Average, 1)
            CpuReposoPct = [math]::Round($cpuPct, 3)
            CpuMs        = [math]::Round($cpuTotal, 0)
            MuestreoMs   = [math]::Round($ms, 0)
            VentanaMs    = $ventanaMs
            Titulo       = $titulo
            TituloAntes  = $tituloAntes
            TituloDespues = $tituloDespues
            PorTipo      = $resumen
            Detalle      = @($filas | Sort-Object PrivadaMB -Descending)
        }
    }
    finally {
        $cierre = Stop-Arbol $raizPid
        if ($null -eq $previo) { Remove-Item Env:TECNONAV_DATOS -ErrorAction SilentlyContinue } else { $env:TECNONAV_DATOS = $previo }
        Start-Sleep -Seconds 2
    }

    # Avisos de proceso caido en el registro de la prueba (R15): el cierre normal no debe dejarlos.
    $avisos = 0
    if ($Datos) {
        $log = Join-Path $Datos 'logs\tecnonav.log'
        if (Test-Path -LiteralPath $log) {
            try {
                $lineas = [System.IO.File]::ReadAllLines($log, [System.Text.Encoding]::UTF8)
                $avisos = @($lineas | Where-Object { $_ -match 'fall. (el proceso de una p|un proceso auxiliar)' }).Count
            } catch { Write-Warning "${Nombre}: no pude leer $log" }
        }
    }
    $resultado | Add-Member -NotePropertyName CierrePropioMs -NotePropertyValue $cierre.PropioMs
    $resultado | Add-Member -NotePropertyName CierreArbolMs -NotePropertyValue $cierre.ArbolMs
    $resultado | Add-Member -NotePropertyName Forzados -NotePropertyValue $cierre.Forzados
    $resultado | Add-Member -NotePropertyName AvisosFallo -NotePropertyValue $avisos
    $resultado
}

# ---------------------------------------------------------------------------------------------
# Estadistica de varias corridas
# ---------------------------------------------------------------------------------------------

# Mediana, minimo y maximo de una lista de numeros. Ignora nulos. Nulo si no queda ninguno.
function Get-Estadistica($Valores, [int]$Decimales = 2) {
    $v = @($Valores | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ } | Sort-Object)
    if ($v.Count -eq 0) { return $null }
    $n = $v.Count
    if ($n % 2 -eq 1) { $med = $v[($n - 1) / 2] } else { $med = ($v[$n / 2 - 1] + $v[$n / 2]) / 2 }
    [pscustomobject]@{
        Mediana = [math]::Round($med, $Decimales)
        Min     = [math]::Round($v[0], $Decimales)
        Max     = [math]::Round($v[$n - 1], $Decimales)
    }
}

# "mediana (min a max)" para tablas.
function Format-Estadistica($Estadistica, [string]$Formato = '0.0') {
    if ($null -eq $Estadistica) { return 'n/d' }
    $c = [System.Globalization.CultureInfo]::InvariantCulture
    $m = $Estadistica.Mediana.ToString($Formato, $c)
    if ($Estadistica.Min -eq $Estadistica.Max) { return $m }
    "$m ($($Estadistica.Min.ToString($Formato, $c)) a $($Estadistica.Max.ToString($Formato, $c)))"
}

# Junta las corridas de un mismo navegador y escenario en una sola fila con estadistica.
function Merge-Corridas([string]$Nombre, $Corridas) {
    $Corridas = @($Corridas)
    $propio = @($Corridas | ForEach-Object {
        $f = $_.PorTipo | Where-Object { $_.Tipo -eq 'propio' } | Select-Object -First 1
        if ($f) { $f.CpuMs } else { 0 }
    })
    $forzados = 0
    $avisosFallo = 0
    foreach ($c in $Corridas) {
        $forzados = [math]::Max($forzados, [int]$c.Forzados)
        $avisosFallo += [int]$c.AvisosFallo
    }
    $tipos = @($Corridas | ForEach-Object { $_.PorTipo | ForEach-Object { $_.Tipo } } | Sort-Object -Unique)
    $porTipo = @(foreach ($t in $tipos) {
        $porCorrida = @($Corridas | ForEach-Object {
            $f = $_.PorTipo | Where-Object { $_.Tipo -eq $t } | Select-Object -First 1
            if ($f) { $f } else { [pscustomobject]@{ N = 0; PrivadaMB = 0; TrabajoMB = 0; CpuMs = 0 } }
        })
        [pscustomobject]@{
            Tipo      = $t
            N         = (Get-Estadistica ($porCorrida | ForEach-Object { $_.N }) 0).Mediana
            PrivadaMB = (Get-Estadistica ($porCorrida | ForEach-Object { $_.PrivadaMB }) 1).Mediana
            TrabajoMB = (Get-Estadistica ($porCorrida | ForEach-Object { $_.TrabajoMB }) 1).Mediana
            CpuMs     = (Get-Estadistica ($porCorrida | ForEach-Object { $_.CpuMs }) 0).Mediana
        }
    })
    [pscustomobject]@{
        Navegador    = $Nombre
        Corridas     = $Corridas.Count
        Procesos     = Get-Estadistica ($Corridas | ForEach-Object { $_.Procesos }) 0
        PrivadaMB    = Get-Estadistica ($Corridas | ForEach-Object { $_.PrivadaMB }) 1
        PrivadaMaxMB = Get-Estadistica ($Corridas | ForEach-Object { $_.PrivadaMaxMB }) 1
        TrabajoMB    = Get-Estadistica ($Corridas | ForEach-Object { $_.TrabajoMB }) 1
        CpuReposoPct = Get-Estadistica ($Corridas | ForEach-Object { $_.CpuReposoPct }) 3
        CpuPropioMs  = Get-Estadistica $propio 0
        VentanaMs    = Get-Estadistica ($Corridas | ForEach-Object { $_.VentanaMs }) 0
        CierrePropioMs = Get-Estadistica ($Corridas | ForEach-Object { $_.CierrePropioMs }) 0
        CierreArbolMs  = Get-Estadistica ($Corridas | ForEach-Object { $_.CierreArbolMs }) 0
        Forzados     = $forzados
        AvisosFallo  = $avisosFallo
        Titulos      = @($Corridas | ForEach-Object { $_.Titulo })
        PorTipo      = @($porTipo | Sort-Object PrivadaMB -Descending)
    }
}

# ---------------------------------------------------------------------------------------------
# Contexto, escenarios y utilidades de las pruebas
# ---------------------------------------------------------------------------------------------

# Version del runtime Evergreen de WebView2 (valor pv en el registro de EdgeUpdate).
function Get-VersionRuntimeWebView2 {
    $guid = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    $rutas = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$guid",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$guid",
        "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$guid"
    )
    foreach ($ruta in $rutas) {
        $v = (Get-ItemProperty -LiteralPath $ruta -Name pv -ErrorAction SilentlyContinue).pv
        if ($v) { return [string]$v }
    }
    'desconocida'
}

function Find-Brave([string]$Indicado = '') {
    if ($Indicado) { return $Indicado }
    $candidatos = @(
        "$env:ProgramFiles\BraveSoftware\Brave-Browser\Application\brave.exe",
        "${env:ProgramFiles(x86)}\BraveSoftware\Brave-Browser\Application\brave.exe",
        "$env:LOCALAPPDATA\BraveSoftware\Brave-Browser\Application\brave.exe"
    )
    $candidatos | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}

# Datos para la cabecera de cualquier informe de medicion.
function Get-ContextoMedicion([string]$TecnoNav, [string]$Brave = '') {
    $repo = Split-Path -Parent $PSScriptRoot
    $commit = 'desconocido'
    if (Get-Command git -ErrorAction SilentlyContinue) {
        try {
            $c = (& git -C $repo rev-parse --short HEAD 2>$null)
            if ($LASTEXITCODE -eq 0 -and $c) {
                $commit = ([string]$c).Trim()
                $sucio = (& git -C $repo status --porcelain -- crates Cargo.toml Cargo.lock 2>$null)
                if ($sucio) { $commit += ' (con cambios sin commit)' }
            }
        } catch { }
    }
    $bytes = 0L
    if ($TecnoNav -and (Test-Path $TecnoNav)) { $bytes = (Get-Item $TecnoNav).Length }
    $versionBrave = 'no usado'
    if ($Brave -and (Test-Path $Brave)) { $versionBrave = (Get-Item $Brave).VersionInfo.ProductVersion }
    [pscustomobject]@{
        RuntimeWebView2   = Get-VersionRuntimeWebView2
        Brave             = $versionBrave
        Commit            = $commit
        ExeBytes          = $bytes
        ExeMB             = [math]::Round($bytes / 1MB, 2)
        MsedgeEnEjecucion = [bool](Get-Process -Name msedge -ErrorAction SilentlyContinue)
        Hilos             = [Environment]::ProcessorCount
        RamGB             = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
        Windows           = [string][Environment]::OSVersion.Version
    }
}

# Sitios publicos comunes. 1 = solo Wikipedia; 6 = el conjunto historico; 15 = todos.
function Get-SitiosPrueba([int]$Cantidad = 6) {
    $todos = @(
        'https://www.google.com/search?q=barranquilla',
        'https://es.wikipedia.org/wiki/Barranquilla',
        'https://www.youtube.com/',
        'https://github.com/rust-lang/rust',
        'https://www.mercadolibre.com.co/',
        'https://www.eltiempo.com/',
        'https://es.wikipedia.org/wiki/Colombia',
        'https://www.bbc.com/mundo',
        'https://stackoverflow.com/questions',
        'https://www.reddit.com/',
        'https://www.amazon.com/',
        'https://www.nytimes.com/',
        'https://edition.cnn.com/',
        'https://www.elespectador.com/',
        'https://docs.rs/'
    )
    if ($Cantidad -le 1) { return @($todos[1]) }
    @($todos | Select-Object -First $Cantidad)
}

function Join-Direcciones($Direcciones) {
    (@($Direcciones) | ForEach-Object { '"' + $_ + '"' }) -join ' '
}

# Consentimiento de la primera ejecucion ya respondido, todo lo opcional apagado. Sin el, TECNO NAV
# abre la pagina de consentimiento como pestana extra en cada medicion (desde la 3.7).
$script:ConsentimientoPrueba = '"consentimiento":{"version":1,"fecha":"2026-11-25T00:00:00Z","smartscreen":false,"reportes_fallos":false,"estadisticas":false}'

# Escribe el ajustes.json de prueba con el plazo de suspension. Rango valido del navegador: 5 a 86400 s.
function Write-AjustesPrueba([string]$Carpeta, [int]$SuspenderSegundos) {
    if ($SuspenderSegundos -lt 5 -or $SuspenderSegundos -gt 86400) { throw 'SuspendSeconds debe estar entre 5 y 86400' }
    New-Item -ItemType Directory -Force $Carpeta | Out-Null
    $json = '{"version":1,"pestanas":{"suspender_tras_segundos":' + $SuspenderSegundos + '},' + $script:ConsentimientoPrueba + '}'
    [System.IO.File]::WriteAllText((Join-Path $Carpeta 'ajustes.json'), $json, (New-Object System.Text.UTF8Encoding($false)))
}

# Carpeta plantilla de un perfil ya usado: arranca el navegador sin direcciones, fuera de pantalla,
# y espera a que exista cada archivo de $Listo (rutas relativas a $Carpeta) o, si no hay ninguno,
# $Espera segundos. Sirve para que ninguna corrida mida la descarga de listas o componentes: con
# un perfil vacio las paginas cargan sin filtro y abren mas procesos. Con $Datos, el navegador es
# TECNO NAV (TECNONAV_DATOS = $Carpeta); sin el, $Argumentos ya apunta al perfil.
function Initialize-Plantilla {
    param(
        [string]$Nombre,
        [string]$Exe,
        [string]$Carpeta,
        [string]$Argumentos = '',
        [switch]$Datos,
        [string[]]$Listo = @(),
        [int]$Espera = 90
    )
    New-Item -ItemType Directory -Force $Carpeta | Out-Null
    $previo = $env:TECNONAV_DATOS
    if ($Datos) {
        $env:TECNONAV_DATOS = $Carpeta
        $ajustes = Join-Path $Carpeta 'ajustes.json'
        if (-not (Test-Path $ajustes)) {
            [System.IO.File]::WriteAllText($ajustes, '{"version":1,' + $script:ConsentimientoPrueba + '}', (New-Object System.Text.UTF8Encoding($false)))
        }
    }
    Write-Host "== Preparando perfil usado de $Nombre"
    $raizPid = [DesgloseWin32]::StartBackground($Exe, $Argumentos, [DesgloseWin32]::OffscreenX())
    try {
        $reloj = [System.Diagnostics.Stopwatch]::StartNew()
        while ($reloj.Elapsed.TotalSeconds -lt $Espera) {
            if ($Listo.Count -gt 0) {
                $faltan = @($Listo | Where-Object { -not (Test-Path (Join-Path $Carpeta $_)) })
                if ($faltan.Count -eq 0) { break }
            }
            Start-Sleep -Seconds 1
        }
        if ($Listo.Count -gt 0) {
            $faltan = @($Listo | Where-Object { -not (Test-Path (Join-Path $Carpeta $_)) })
            if ($faltan.Count -gt 0) { throw "${Nombre}: el perfil no quedo listo en $Espera s (faltan: $($faltan -join ', '))" }
        }
        # Margen para que terminen de escribirse los archivos.
        Start-Sleep -Seconds 3
    }
    finally {
        $null = Stop-Arbol $raizPid
        if ($null -eq $previo) { Remove-Item Env:TECNONAV_DATOS -ErrorAction SilentlyContinue } else { $env:TECNONAV_DATOS = $previo }
        Start-Sleep -Seconds 2
    }
    $Carpeta
}

# Copia una plantilla de Initialize-Plantilla a la carpeta de una corrida.
function Copy-Plantilla([string]$Plantilla, [string]$Destino) {
    New-Item -ItemType Directory -Force $Destino | Out-Null
    Copy-Item (Join-Path $Plantilla '*') $Destino -Recurse -Force
}

# Archivos que indican que el escudo de TECNO NAV ya tiene sus motores compilados y los recursos
# de uBlock Origin convertidos. Sin estos ultimos, cada corrida los bajaba por red a los 2 o 3 s y
# volvia a armar los motores en plena medicion (pico de unos 19 MB y cifras no comparables).
$script:EscudoListo = @('escudo\estado.txt', 'escudo\motor-contenido.dat', 'escudo\motor-amenazas.dat', 'escudo\recursos-*.txt')

# Argumentos de Brave: perfil nuevo, sin asistente, ventana fuera de pantalla. Con -SinOclusion
# desactiva la deteccion nativa de ventana tapada (validacion del sesgo V1; solo en el navegador de referencia).
function Get-ArgumentosBrave([string]$Perfil, $Direcciones, [switch]$SinOclusion) {
    $a = "--user-data-dir=`"$Perfil`" --no-first-run --no-default-browser-check " +
        "--window-position=$([DesgloseWin32]::OffscreenX()),0 --window-size=1280,800"
    if ($SinOclusion) { $a += ' --disable-features=CalculateNativeWinOcclusion' }
    "$a $(Join-Direcciones $Direcciones)"
}

# ---------------------------------------------------------------------------------------------
# Modo guion
# ---------------------------------------------------------------------------------------------

if ($MyInvocation.InvocationName -ne '.') {
    $r = Invoke-Medicion -Nombre 'medicion' -Exe $Exe -Argumentos $Argumentos -Datos $Datos `
        -Espera $Espera -Muestreo $Muestreo -Minimizado:$Minimizado
    $texto = ($r.Detalle | Format-Table Pid, Tipo, PrivadaMB, TrabajoMB, CpuMs -AutoSize | Out-String)
    $texto += "Total privada: $($r.PrivadaMB) MB, conjunto de trabajo: $($r.TrabajoMB) MB, CPU en $([math]::Round($r.MuestreoMs / 1000, 0)) s: $($r.CpuMs) ms, procesos: $($r.Procesos), ventana visible: $($r.VentanaMs) ms`n"
    $texto += "Cierre: tecnonav.exe $($r.CierrePropioMs) ms, arbol vacio $($r.CierreArbolMs) ms, forzados $($r.Forzados), avisos de proceso caido $($r.AvisosFallo)`n"
    $texto += "`nPor tipo:`n" + ($r.PorTipo | Format-Table Tipo, N, PrivadaMB, TrabajoMB, CpuMs -AutoSize | Out-String)
    if ($Salida) { Set-Content -Path $Salida -Value $texto -Encoding utf8 }
    $texto
}
