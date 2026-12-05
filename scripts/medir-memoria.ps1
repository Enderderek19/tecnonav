# Memoria privada y número de procesos de un proceso y todos sus descendientes.
# Sirve para medir un navegador completo (su proceso principal más los del motor).
#
# Ejemplo:
#   .\scripts\medir-memoria.ps1 -RootPid 1234
#
# Devuelve un objeto con: Procesos, PrivadaMB, TrabajoMB.

param(
    [Parameter(Mandatory)] [int]$RootPid
)

$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
$children = @{}
foreach ($p in $all) {
    $parent = [int]$p.ParentProcessId
    if (-not $children.ContainsKey($parent)) { $children[$parent] = New-Object System.Collections.Generic.List[int] }
    $children[$parent].Add([int]$p.ProcessId)
}

$tree = New-Object System.Collections.Generic.List[int]
$queue = New-Object System.Collections.Generic.Queue[int]
$queue.Enqueue($RootPid)
while ($queue.Count -gt 0) {
    $current = $queue.Dequeue()
    if ($tree.Contains($current)) { continue }
    $tree.Add($current)
    if ($children.ContainsKey($current)) { foreach ($child in $children[$current]) { $queue.Enqueue($child) } }
}

$private = 0L
$working = 0L
$count = 0
foreach ($id in $tree) {
    $proc = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($proc) {
        $private += $proc.PrivateMemorySize64
        $working += $proc.WorkingSet64
        $count++
    }
}

[pscustomobject]@{
    Procesos  = $count
    PrivadaMB = [math]::Round($private / 1MB, 1)
    TrabajoMB = [math]::Round($working / 1MB, 1)
}
