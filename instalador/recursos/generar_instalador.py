"""Imagenes del asistente de instalacion (Inno Setup 6.7, PNG) con la marca TECNOSOFTT."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

PRODUCTO = "TECNO NAV"
SUBTITULO = "Navegador web"
AQUI = Path(__file__).resolve().parent
LOGO = AQUI / "logo_tecnosoftt.png"          # logo TS con fondo transparente
FUENTES = AQUI.parent / "fuentes"            # carpeta con las Inter
SALIDA = AQUI / "instalador"

NAVY_OSCURO = (0x0B, 0x1E, 0x37)
TEAL = (0x59, 0xC7, 0xCF)
GRIS = (0x5F, 0x6C, 0x7B)
TEXTO_CLARO = (0xB7, 0xC6, 0xD8)
BLANCO = (0xFF, 0xFF, 0xFF)
FONDO_ALTO, FONDO_BAJO = (0xFF, 0xFF, 0xFF), (0xEC, 0xF4, 0xF8)

GRANDES = [(164, 314), (192, 386), (246, 459), (273, 556), (328, 628), (355, 700), (410, 797)]
CHICOS = [(55, 55), (64, 68), (83, 80), (92, 97), (110, 106), (119, 123), (138, 140)]
X = 4  # se dibuja 4 veces mas grande y se reduce: texto nitido

def fuente(n, t): return ImageFont.truetype(str(FUENTES / n), max(1, round(t)))
def logo():
    im = Image.open(LOGO).convert("RGBA"); return im.crop(im.getbbox())
def centrado(d, ancho, y, texto, f, color):
    x0, _, x1, _ = d.textbbox((0, 0), texto, font=f)
    d.text(((ancho - (x1 - x0)) / 2 - x0, y), texto, font=f, fill=color)

def grande(ancho, alto):
    W, H = ancho * X, alto * X; u = W / 164
    im = Image.new("RGB", (W, H)); d = ImageDraw.Draw(im)
    for y in range(H):
        t = y / (H - 1)
        d.line([(0, y), (W, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(FONDO_ALTO, FONDO_BAJO)))
    pie = round(H * 0.22)
    m = logo(); lw = round(W * 0.56); lh = round(m.height * lw / m.width)
    m = m.resize((lw, lh), Image.LANCZOS); y0 = round((H - pie) * 0.20)
    im.paste(m, ((W - lw) // 2, y0), m)
    y = y0 + lh + 14 * u
    centrado(d, W, y, PRODUCTO, fuente("Inter-SemiBold.ttf", 21 * u), NAVY_OSCURO)
    y += 31 * u; b = 26 * u
    d.rounded_rectangle([(W - b) / 2, y, (W + b) / 2, y + 3 * u], radius=1.5 * u, fill=TEAL)
    y += 10 * u
    centrado(d, W, y, SUBTITULO, fuente("Inter-Regular.ttf", 10.5 * u), GRIS)
    d.rectangle([0, H - pie, W, H], fill=NAVY_OSCURO)
    d.rectangle([0, H - pie, W, H - pie + 3 * u], fill=TEAL)
    y = H - pie + (pie - 3 * u) / 2 - 22 * u
    centrado(d, W, y, "Desarrollado por", fuente("Inter-Regular.ttf", 9 * u), TEXTO_CLARO)
    centrado(d, W, y + 13 * u, "TECNOSOFTT", fuente("Inter-SemiBold.ttf", 14 * u), BLANCO)
    centrado(d, W, y + 32 * u, "tecnosoftt.com", fuente("Inter-Medium.ttf", 9 * u), TEAL)
    return im.resize((ancho, alto), Image.LANCZOS)

def chico(ancho, alto):
    W, H = ancho * X, alto * X
    im = Image.new("RGBA", (W, H), (0, 0, 0, 0)); m = logo()
    e = min(W, H) * 0.86 / max(m.width, m.height)
    m = m.resize((round(m.width * e), round(m.height * e)), Image.LANCZOS)
    im.paste(m, ((W - m.width) // 2, (H - m.height) // 2), m)
    return im.resize((ancho, alto), Image.LANCZOS)

SALIDA.mkdir(exist_ok=True)
for a, h in GRANDES: grande(a, h).save(SALIDA / f"asistente-grande-{a}.png", optimize=True)
for a, h in CHICOS: chico(a, h).save(SALIDA / f"asistente-chico-{a}.png", optimize=True)
print("Listo:", SALIDA)
