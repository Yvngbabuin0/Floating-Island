# Animación de la isla: enfoque del prototipo

Este documento explica cómo está hecho el prototipo de la animación de expansión
de la isla (hover y clic, anclada arriba al centro) y qué falta para llevarlo a
la app real.

## Cómo probarlo

```sh
cargo run --bin island-prototype
```

| Acción | Resultado |
| --- | --- |
| Acercar el cursor a la isla | Crece de forma continua según la distancia |
| Clic en la isla | Se expande en un panel con rebote |
| Mover el cursor por la fila | Los elementos se amplían como los iconos del Dock |
| Clic en un elemento | El elemento bota |
| Clic fuera o `Esc` | Se contrae |
| `S` | Cámara lenta (x0.2) para ajustar curvas |
| `D` | Muestra la zona de influencia del hover |

Sin pantalla (CI, servidor) se pueden generar capturas de un guion fijo:

```sh
cargo run --bin island-prototype -- --snapshots out/
cargo test
```

| Reposo | Hover encima | Rebote al expandir |
| --- | --- | --- |
| ![reposo](img/01-reposo.png) | ![hover](img/03-hover-encima.png) | ![rebote](img/05-rebote.png) |

| Aumento tipo Dock | Bote de un elemento |
| --- | --- |
| ![aumento](img/07-aumento-dock.png) | ![bote](img/08-bote.png) |

## Qué se toma del Dock de macOS

El Dock tiene tres rasgos que se reconocen enseguida y son los que imita el
prototipo:

1. **Aumento por proximidad, no por hover binario.** Un icono no "salta" al
   pasar el cursor por encima: crece en función de la distancia al puntero,
   con una caída suave, y sus vecinos también crecen un poco y se apartan.
2. **Física de muelle.** Todo se mueve con muelles amortiguados, así que las
   animaciones se pueden interrumpir y cambiar de dirección sin saltos.
3. **Rebote.** Al abrir algo hay un pequeño exceso y vuelta (el bote de un
   icono al lanzar una app).

En la isla eso se traduce en:

- **Reposo → hover:** la píldora crece hasta un 22 % de ancho y 18 % de alto
  según la proximidad del cursor, empezando a 140 pt del borde. No hay cambio de
  estado: es una función continua de la posición, como en el Dock.
- **Clic → expandida:** muelle con rebote visible hasta el panel, y el
  contenido aparece en el último tramo para no verse aplastado.
- **Dentro de la isla expandida:** una fila de elementos con el aumento del
  Dock (hasta 1,8x) y el bote al pulsarlos.
- **Cierre:** muelle más amortiguado que el de apertura, para que la píldora no
  rebote al volver.

## Arquitectura

El código se divide en dos partes para que la lógica no dependa del backend
gráfico, que todavía no está decidido:

```
src/anim/spring.rs    Muelle 1D (response + damping_fraction)
src/anim/magnify.rs   Curva y reparto de la fila tipo Dock
src/anim/island.rs    Máquina de estados de la isla
src/bin/island_prototype.rs   Ventana de prueba (winit + softbuffer + tiny-skia)
```

`Island` recibe eventos (`pointer_moved`, `click`, `collapse`), avanza con
`update(dt)` y devuelve un `IslandFrame` con lo que hay que pintar (rectángulo,
radio, opacidad del contenido y posición de cada elemento). El binario solo
traduce eventos de ventana y pinta ese frame, así que cambiar de backend no
toca la animación.

### Muelles

Se usa la misma parametrización que Apple en SwiftUI
(`spring(response:dampingFraction:)`), porque es la forma más directa de copiar
y ajustar valores que "se sienten" como macOS:

- `response`: duración aproximada de una oscilación, en segundos.
- `damping_fraction`: 1,0 llega sin pasarse; por debajo de 1,0 rebota.

Internamente es un oscilador de masa 1 con `k = (2π / response)²` y
`c = 2 · ζ · √k`, integrado con Euler semi-implícito en subpasos de 1/240 s.
Los subpasos hacen que un frame lento (200 ms) no desestabilice el muelle, y
como el muelle guarda su velocidad, cambiar el destino a mitad de animación
(por ejemplo, cerrar mientras se abre) continúa sin saltos.

| Movimiento | response | damping_fraction |
| --- | --- | --- |
| Hover | 0,22 | 0,90 |
| Expandir | 0,50 | 0,68 |
| Contraer | 0,38 | 0,88 |
| Entrada y salida del aumento | 0,18 | 1,00 |
| Bote de un elemento | 0,42 | 0,28 |

Todos están en `IslandConfig::default()` y son el primer sitio que tocar para
ajustar la sensación.

### Curva de aumento

Cada elemento escala según `1 + (max − 1) · cos²(π/2 · d / rango)`, donde `d`
es la distancia horizontal del cursor al centro del elemento y la curva vale 0
a partir del rango (2,6 veces el tamaño base). La `cos²` tiene pendiente nula en
los extremos, así que un elemento entra y sale de la zona de influencia sin
escalón.

Dos detalles copiados del Dock que evitan temblores:

- La escala se calcula con la posición **en reposo** de cada elemento, no con
  la desplazada. Si se usara la desplazada, el aumento cambiaría su propia
  entrada y los iconos vibrarían.
- Por la misma razón, el hover de la píldora se mide contra el rectángulo en
  reposo, no contra el ya agrandado.

Tras calcular las escalas, la fila se reparte de nuevo con el hueco fijo entre
elementos y centrada en la isla, de modo que los vecinos se apartan sin
solaparse (hay un test que lo comprueba en todo el recorrido del cursor).

Como la isla cuelga del borde superior, los elementos crecen y botan hacia
abajo, al revés que en el Dock, que está abajo y crece hacia arriba.

## Limitaciones del prototipo

- **Ventana normal, no flotante.** La isla va arriba al centro de una ventana
  que simula el escritorio. `softbuffer` no soporta transparencia, así que una
  ventana sin bordes, transparente y siempre encima necesita otro backend (ver
  abajo).
- **Pintado en CPU.** Suficiente para una isla pequeña a 60–120 Hz, pero en la
  app real conviene la GPU o, mejor, delegar en el compositor del sistema.
- **Esquinas circulares.** macOS usa esquinas de curvatura continua
  ("squircle"); aquí son arcos de Bézier normales.
- **Sin texto.** La cabecera del panel son barras de relleno.
- **Sin accesibilidad.** Falta respetar "Reducir movimiento" (sustituir los
  muelles por fundidos cortos) y el foco con teclado.

## Siguientes pasos propuestos

1. **Ventana flotante real.** Ventana sin decoración, transparente, siempre
   encima y colocada arriba al centro del monitor activo. Opciones:
   - `winit` + `wgpu` (o `vello`) para pintar con transparencia; multiplataforma.
   - En macOS, un `NSPanel` no activable a nivel de barra de estado vía
     `objc2-app-kit`, para que la isla no robe el foco al pulsarla.
2. **Zona de hover fuera de la ventana.** La ventana solo recibe el ratón
   cuando el cursor está encima, así que el crecimiento por proximidad necesita
   una ventana algo mayor que la isla, con clics que la atraviesen fuera de la
   forma (`set_cursor_hittest`), o leer la posición global del cursor.
3. **Squircle y texto** (por ejemplo con `cosmic-text`).
4. **Reducir movimiento** y ajuste fino de las curvas con la tecla `S`.
