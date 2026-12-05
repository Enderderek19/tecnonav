# Mediciones

Informes de rendimiento de TECNO NAV. Los generan los guiones de `scripts\`; no se escriben a mano.

| Archivo | Qué es |
|---|---|
| `AAAA-MM-DD_HHMM-brave.md` y `.json` | Una comparación contra Brave (`comparar-brave.ps1`): mediana, mínimo y máximo de las corridas, memoria privada y conjunto de trabajo, CPU, desglose por tipo de proceso y la cabecera con runtime de WebView2, versión de Brave, commit y tamaño del ejecutable. El JSON lleva las mismas cifras. |
| `linea-base.json` | Mediana de tres corridas por escenario. La lee `presupuesto.ps1`. Solo se mueve con PUERTA Presupuesto y su fila en `docs/decisiones.md`. |

## Guiones

```powershell
.\scripts\presupuesto.ps1 -Rapido          # arranque, 6 pestañas y reposo contra la línea base (sale con 1 si falla)
.\scripts\presupuesto.ps1 -Completo        # todos los escenarios, con Brave, 3 corridas
.\scripts\presupuesto.ps1 -FijarLineaBase  # escribe linea-base.json (solo tras la puerta)
.\scripts\comparar-brave.ps1 -Tabs 15 -Runs 3
.\scripts\comparar-brave.ps1 -Minimized -BraveNoOcclusion -Runs 1   # valida el sesgo de la ventana fuera de pantalla
.\scripts\desglose.ps1 -Datos D:\TECNONAV-BUILD\datos-prueba         # desglose por tipo de un solo lanzamiento
```

Reglas: nunca dos mediciones a la vez ni con `cargo` o `tecnonav.exe` en marcha (falsea la CPU). Las ventanas nacen fuera de pantalla y sin quitar el foco; `TECNONAV_DATOS` apunta a carpetas de prueba, nunca al perfil real.

## Cómo leer una cifra

- Memoria privada: compromiso de memoria del árbol. Conjunto de trabajo: RAM física. Ocultar, bajar la memoria o suspender una vista baja sobre todo la segunda.
- CPU: porcentaje del equipo entre la primera y la última muestra. `tecnonav.exe` en reposo: 20 ms o menos en 20 s.
- Comparar solo informes con el mismo runtime de WebView2: un cambio de runtime puede mover las cifras sin tocar el código.
- Escenarios: `arranque`, `1`, `6`, `6s` (suspensión a 30 s), `15`, `reposo`, `minimizado`.
