# DESIGN.md: Mic Relay

Identidad "washi / urushi": papel y tinta en claro, laca oscura en oscuro, un solo acento bermellón.
La base es la paleta actual de la PC (`ui/theme.rs`); Android pasa a usarla.

## 1. Producto

- **Tipo:** herramienta de operación, desktop (CreamUI) + mobile (Compose).
- **Personalidad:** sobria, instrumental, de papel.
- **Densidad:** PC densa; Android holgada para usar con el pulgar.

## 2. Color

| Token | Claro | Oscuro |
|---|---|---|
| `bg-canvas` | `#F2EEE6` oklch(0.950 0.011 85) | `#1B1A18` oklch(0.218 0.004 85) |
| `bg-surface` | `#FCFAF6` oklch(0.986 0.006 85) | `#232220` oklch(0.252 0.004 85) |
| `text-primary` | `#23211D` oklch(0.248 0.008 85) | `#ECE6DA` oklch(0.926 0.017 85) |
| `text-muted` | `#5F594F` oklch(0.467 0.018 81) | `#ABA395` oklch(0.718 0.022 82) |
| `text-hint` | `#6F685C` oklch(0.520 0.020 81) | `#958D80` oklch(0.647 0.021 80) |
| `border-subtle` | `#DED7CA` oklch(0.881 0.019 83) | `#35322D` oklch(0.318 0.010 81) |
| `border-strong` | `#C3BAA9` oklch(0.792 0.026 83) | `#4A463F` oklch(0.396 0.013 82) |
| `accent` | `#C8402B` oklch(0.564 0.176 32) | `#C9452E` oklch(0.572 0.172 32) |
| `on-accent` | `#FFF9F2` | `#FFF9F2` |

Estados (`ok`, `warn`, `error`, `idle`): usar las ternas tinta/fondo/punto de `theme.rs`.
Texto normal con contraste mínimo 4.5:1.

## 3. Estado de conexión (igual en las dos apps)

| Estado | Marca | Etiqueta |
|---|---|---|
| `ok` | `○` | En vivo |
| `warn` | `△` | Esperando / Conectando |
| `error` | `×` | Sin conexión |
| `idle` | `-` | Detenido |

El estado nunca se comunica solo con color.

## 4. Forma y espacio

- Radios: PC 2 a 4 px; Android 4 a 8 dp. Sin píldoras de 999.
- Espaciado: 4, 8, 12, 16, 24.
- Panel: título en una franja, borde de 1 px, sin sombra y sin paneles anidados.
- Objetivo táctil en Android: 48 dp como mínimo.

## 5. Tipografía

- PC: Segoe UI (11.5 / 13 / 16 / 22).
- Android: fuente del sistema (12 / 14 / 16 / 20 sp) definida en `Typography`, sin tamaños sueltos.
- Cifras (IP, puertos, latencia, fps, huella): monoespaciada.

## 6. Vocabulario

Mismos nombres en las dos apps: Micrófono, Cámara, Parlante, Control; Iniciar / Detener; Emparejar; Huella.

## 7. Movimiento y accesibilidad

- Solo transiciones de opacidad o posición, 150 a 200 ms; respetar la reducción de movimiento.
- Todo control con estados presionado, foco y deshabilitado.

## 8. Prohibido

Gradientes violeta, glassmorphism, tarjetas anidadas, emojis en encabezados o botones,
colores hex sueltos fuera de los tokens.
