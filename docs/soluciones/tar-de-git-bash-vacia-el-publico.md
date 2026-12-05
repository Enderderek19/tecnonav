# El tar de Git Bash vació el código público

**Síntoma:** `publicar-version.ps1` corrido desde Git Bash (`! powershell ...` en Claude Code) mostró `/usr/bin/tar: Cannot connect to D: resolve failed` y siguió. El commit `819b745` del repositorio público borró los 381 archivos y la etiqueta `v1.16.0` quedó sobre un árbol vacío.

**Causa:** PowerShell heredó el `PATH` de Git Bash y `tar` resolvió al de MSYS, que interpreta `D:\...` como `equipo:ruta` (un tar remoto). No extrajo nada, el guion no miraba `$LASTEXITCODE` y `git add -A` sobre la carpeta vacía registró el borrado de todo.

**Solución:** `scripts/publicar-version.ps1` llama a `$env:SystemRoot\System32\tar.exe`, revisa el código de salida y exige `Cargo.toml`, `crates` y al menos 100 archivos antes de commitear. `-SoloCodigo` vuelve a subir el código y mueve la etiqueta.

**Cómo detectarlo antes:** en un guion de PowerShell, llamar los ejecutables externos con ruta completa cuando existan en Git Bash con el mismo nombre (`tar`, `find`, `sort`), revisar `$LASTEXITCODE` después de cada uno y validar lo que se va a subir antes de `git add -A`.
