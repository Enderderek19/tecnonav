# Lanza un ejecutable, espera, captura su ventana principal a un PNG y lo cierra.
#
# Corre en segundo plano: la ventana nace fuera de la pantalla y sin activarse, así que no
# tapa nada ni quita el foco a quien esté trabajando. La captura usa PrintWindow, que no
# necesita que la ventana esté a la vista y también recoge contenido acelerado por GPU.
# Con -Visible la ventana se abre normal, en pantalla.
#
# Ejemplo:
#   .\scripts\capturar-ventana.ps1 -Exe D:\TECNONAV-BUILD\target\debug\tecnonav.exe `
#       -Arguments 'https://tecnosoftt.com' -Out D:\TECNONAV-BUILD\capturas\inicio.png -Width 1280 -Height 800

param(
    # Ejecutable a lanzar. No hace falta si se usa -AttachPid.
    [string]$Exe = '',
    [string]$Arguments = '',
    # Captura un proceso que ya corre en vez de lanzar uno. Implica -KeepOpen.
    [int]$AttachPid = 0,
    [Parameter(Mandatory)] [string]$Out,
    # Espera antes de capturar. Admite decimales.
    [double]$WaitSeconds = 8,
    # Tamaño de ventana en píxeles. Cero deja el tamaño inicial.
    [int]$Width = 0,
    [int]$Height = 0,
    # Deja el proceso abierto después de capturar.
    [switch]$KeepOpen,
    # Abre la ventana en pantalla y con foco, como la abriría una persona.
    [switch]$Visible
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class CapturaWin32 {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct STARTUPINFO {
        public int cb; public string lpReserved, lpDesktop, lpTitle;
        public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2; public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }

    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags,
        IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);

    // Borde derecho del escritorio completo (todos los monitores).
    public static int OffscreenX() { return GetSystemMetrics(76) + GetSystemMetrics(78) + 200; }

    // Lanza el proceso con la ventana en (x, y), sin activarla (SW_SHOWNOACTIVATE).
    // La posición y el tamaño valen porque la aplicación crea su ventana con CW_USEDEFAULT.
    public static int StartBackground(string exe, string args, int x, int y, int w, int h) {
        var si = new STARTUPINFO();
        si.cb = Marshal.SizeOf(typeof(STARTUPINFO));
        si.dwFlags = 0x1 | 0x4 | (w > 0 && h > 0 ? 0x2 : 0);   // USESHOWWINDOW | USEPOSITION | USESIZE
        si.wShowWindow = 4;
        si.dwX = x; si.dwY = y; si.dwXSize = w; si.dwYSize = h;
        var cmd = new StringBuilder("\"" + exe + "\"" + (string.IsNullOrEmpty(args) ? "" : " " + args));
        PROCESS_INFORMATION pi;
        if (!CreateProcessW(null, cmd, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref si, out pi))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        CloseHandle(pi.hThread); CloseHandle(pi.hProcess);
        return pi.dwProcessId;
    }
}
'@
[void][CapturaWin32]::SetProcessDPIAware()

if ($AttachPid -gt 0) {
    $proc = Get-Process -Id $AttachPid
    $KeepOpen = $true
}
elseif ($Exe -and $Visible) {
    $startArgs = @{ FilePath = $Exe; PassThru = $true }
    if ($Arguments) { $startArgs.ArgumentList = $Arguments }
    $proc = Start-Process @startArgs
}
elseif ($Exe) {
    $newPid = [CapturaWin32]::StartBackground($Exe, $Arguments, [CapturaWin32]::OffscreenX(), 0, $Width, $Height)
    $proc = Get-Process -Id $newPid
}
else {
    Write-Output 'FALLA: indique -Exe o -AttachPid'
    exit 1
}

$deadline = (Get-Date).AddSeconds(15)
while ($proc.MainWindowHandle -eq [IntPtr]::Zero -and -not $proc.HasExited -and (Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 200
    $proc.Refresh()
}
if ($proc.HasExited) { Write-Output "FALLA: el proceso terminó antes de mostrar ventana. Código: $($proc.ExitCode)"; exit 1 }
$hwnd = $proc.MainWindowHandle
if ($hwnd -eq [IntPtr]::Zero) { Write-Output 'FALLA: sin ventana principal'; $proc.Kill(); exit 1 }

if ($AttachPid -eq 0 -and $Width -gt 0 -and $Height -gt 0) {
    # Fija el tamaño sin mover, sin traer al frente y sin activar: SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE.
    [void][CapturaWin32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, $Width, $Height, 0x0016)
}
if ($WaitSeconds -gt 0) { Start-Sleep -Milliseconds ([int]($WaitSeconds * 1000)) }
$proc.Refresh()
if ($proc.HasExited) { Write-Output "FALLA: el proceso terminó durante la espera. Código: $($proc.ExitCode)"; exit 1 }

$rect = New-Object CapturaWin32+RECT
[void][CapturaWin32]::GetWindowRect($hwnd, [ref]$rect)
$w = $rect.Right - $rect.Left
$h = $rect.Bottom - $rect.Top
$outDir = Split-Path -Parent $Out
if ($outDir -and -not (Test-Path $outDir)) { New-Item -ItemType Directory -Force $outDir | Out-Null }
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
$ok = [CapturaWin32]::PrintWindow($hwnd, $hdc, 2)
$g.ReleaseHdc($hdc)
$g.Dispose()
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "Captura ${w}x${h} en $Out (PrintWindow: $ok, titulo: '$($proc.MainWindowTitle)', PID $($proc.Id), x=$($rect.Left))"

if (-not $KeepOpen) {
    [void]$proc.CloseMainWindow()
    if ($proc.WaitForExit(5000)) { Write-Output "Cierre limpio, codigo $($proc.ExitCode)" }
    else { $proc.Kill(); Write-Output 'Cierre forzado: la ventana no cerró en 5 s' }
}
