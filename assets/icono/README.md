# Ícono de TECNO NAV

Concepto elegido: **Marco en órbita**. El marco de una ventana de navegador se abre en una esquina como una órbita, con su satélite; arriba lleva la pestaña activa y en el centro la T de TECNOSOFTT, con su palo redondeado.

## Archivos

| Archivo | Para qué |
|---|---|
| `maestro/tecnonav-simbolo.svg` | Símbolo libre a color (teal y T navy). Sobre fondos claros, desde 40 px. |
| `maestro/tecnonav-simbolo-pequeno.svg` | Corte de trazo grueso para 16 a 32 px, sobre fondos claros. |
| `maestro/tecnonav-icono-app.svg` | Ícono de aplicación: baldosa navy, órbita teal y T blanca. Desde 40 px. |
| `maestro/tecnonav-icono-app-pequeno.svg` | El mismo ícono con el corte grueso, para 16 a 32 px. |
| `windows/tecnonav-{16,20,24,32,40,48,64,256}.png` | Ícono de aplicación ya dibujado para cada tamaño de Windows. Lo usa `tn-shell` (ventana, barra de tareas, Alt+Tab). |
| `windows/tecnonav.ico` | Los mismos ocho tamaños en un solo archivo. `tn-app/build.rs` lo incrusta en `tecnonav.exe`. |
| `conceptos/` | Las rondas descartadas, como registro. No se usan en el producto. |

## Reglas

- En Windows siempre va el ícono con baldosa: la T navy no se ve sobre la barra de tareas oscura.
- Por debajo de 40 px se usa el corte grueso, nunca el maestro reducido.
- Colores: teal `#59C7CF`, navy `#16365F`, T blanca sobre la baldosa. Sin degradados, sombras ni brillos.
- Espacio libre alrededor del símbolo libre: al menos el grosor del marco.
- No girar, no estirar, no cambiar la T por otra letra ni separar la pestaña o el satélite.
- Antes de la versión pública: búsqueda de antecedentes marcarios en la SIC y búsqueda inversa de imagen.

## Regenerar los PNG y el .ico

```powershell
node scripts\exportar-icono.mjs assets\icono\maestro assets\icono\windows <ruta a chrome-headless-shell.exe o chrome.exe>
```
