# Trazador de luz: rendimiento

Medición con `crates/ferrous_pathtracer/examples/bench` (960×640, 6 rebotes,
formwork y slab). La referencia de 1024 pasadas vive fuera de git en
`/opt/softwaremaker/ci/ferrous-ref/`. Los tiempos son de **llvmpipe** (software,
sin placa): sirven como proporciones entre etapas, no como tiempos de usuario.

## Tabla antes/después

| Etapa | Escena | ms/pasada fija | ms hasta RMSE ≤ 4 % | Tour 24 cámaras (ms/vista) | Rayos/píxel | Memoria GPU |
|---|---|---:|---:|---:|---:|---:|
| 0. Base (trazador completo) | formwork | 712.4 | pendiente ref | 769.6 | 12 | 46.9 MiB |
| 0. Base (trazador completo) | slab | 819.6 | pendiente ref | 744.3 | 12 | 46.9 MiB |

Notas de la medición base (llvmpipe, 16 pasadas fijas y 1 pasada por cámara del
tour de 24):
- `ms/pasada` es el promedio de las 16 pasadas de la cámara fija; el tour mide
  una pasada por cámara (sin atlas, cada cámara vuelve a trazar todos los rebotes).
- `rayos/píxel` es el presupuesto por pasada del trazador completo:
  1 trazado de camino + 1 rayo de sol por choque, hasta 6 rebotes (12 como tope).
- La memoria suma los objetivos de la imagen (color 32F + albedo/guía 16F,
  dos promedios y dos limpiezas) más la textura de escena empaquetada.
- El objetivo de error es RMSE relativo contra la referencia de 1024 pasadas:
  `rmse(imagen, ref) / rmse(ref, 0)` sobre el resultado resuelto en 8 bits.

## Referencias y comparación de las 4 vistas

Las imágenes de referencia (1024 pasadas) se generan con
`cargo run --example bench -- --reference <escena> <dir>` y las imágenes de
comparación se guardan fuera de git (`tmp/trazador/`). El umbral de calidad
(media ≤ 4 % y máximo por zona ≤ 12 %) se justifica en el informe final.
