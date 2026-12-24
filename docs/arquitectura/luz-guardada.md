# Luz guardada en la pieza: auditoría de reuso y diseño

Alcance: `feat/path-tracer` (etapa 0 en `docs/pathtracer/rendimiento.md`) y la rama
hermana `feat/bim-3d` (`crates/ferrous_bim`). Esta tarea **no programa**: audita lo
que ya existe y decide qué usar, ampliar o descartar. Los números de llvmpipe son
proporciones, no FPS de usuario.

## 1. Tabla de reuso

| Pieza | Dónde (`archivo:línea`) | WebGPU / WebGL2 (evidencia) | Qué le falta | Decisión |
|---|---|---|---|---|
| Formas / primitivas | `ferrous_renderer/src/geometry/primitives/mod.rs:1-21`, `geometry/mesh.rs:24-75` (cubo, esfera, cilindro, toro, plano, cápsula, círculo); `ferrous_bim/src/geometry.rs:40-207` (malla propia de 24 B y cubo unidad); `ferrous_pathtracer/src/scene.rs:127-165` (block/bar/wire/ribbed_slab/floor) y SDF en `shaders/geometry.wgsl:53,99,130` | WebGPU: sí. WebGL2: primitivas/mallas son buffers de vértices (compatibles); `ferrous_bim` usa storage en el shader (`bim_mesh.wgsl:23`) y falla en WebGL2; pathtracer usa sólo texturas/uniforms (`common.wgsl:1-2`) y su shader traduce a GLSL ES 300 (`tests/shaders.rs:7-19`) | No hay registro de formas KONCRETA en el motor; no hay barra doblada; no hay forma con detalle editable en raster; el `PathScene` tiene la lista cerrada de 5 formas | **Ampliar**: registro de formas propias (malla + SDF/módulo WGSL + mapa de charts); usar `Mesh`/`BimMesh` para raster y SDF para trazado. No agregar hormigón/barras/losas al motor |
| Materiales | `ferrous_core/src/scene/material.rs:37-68` (`MaterialDescriptor`), `ferrous_renderer/src/resources/material.rs:154-176` (`MaterialUniformPbr`), `ferrous_bim/src/scene.rs:19-33` (`BimMaterial`), `ferrous_pathtracer/src/scene.rs:16-38` (`Material` cerrado) y `shaders/materials.wgsl:3-157` | WebGPU: sí. WebGL2: `MaterialDescriptor` es CPU; el PBR completo usa `point_lights` como storage (`pbr.wgsl:118`) y no corre con límites WebGL2; pathtracer sí (sólo texturas/uniforms); BIM no (storage) | Falta un `MaterialDescriptor` con material procedural registrable e id/handle de luz guardada; los materiales de obra están dentro de `ferrous_pathtracer`, no en KONCRETA; BIM tiene un subconjunto duplicado | **Ampliar**: `MaterialDescriptor` queda como dueño de los parámetros PBR; material procedural y formas KONCRETA se registran desde KONCRETA; retirar `Material` de pathtracer y `BimMaterial` como fuente de verdad |
| BRDF | `assets/shaders/pbr.wgsl:175-226` (GGX/Smith/Fresnel), `instanced.wgsl:69-92` (copia), `ferrous_bim/src/shaders/bim_mesh.wgsl:77-139` (PBR-lite + ACES), `ferrous_pathtracer/src/shaders/trace.wgsl:22-40` (Fresnel/sol) | WebGPU: sí. WebGL2: pbr/instanced no por storage; BIM no por storage; pathtracer sí (texturas/uniforms) | Hay tres BRDF distintos (PBR, PBR-lite y pathtracer) que dan colores distintos ante la misma luz; no hay módulo WGSL compartido de evaluación directa | **Ampliar/usar**: un solo módulo WGSL de BRDF y tono compartido por raster y trazador; el trazador conserva sólo muestreo por importancia/rebotes |
| Cámara | `ferrous_core/src/scene/camera.rs:27-57` (`Camera`), `ferrous_renderer/src/resources/camera.rs:16-95` (`CameraUniform`), `ferrous_bim/src/camera.rs:42-95,181-350` (`BimCamera`: órbita, paneo, zoom al cursor, encuadre, norma), `ferrous_pathtracer/src/lib.rs:23-47` (`View`, fov horizontal, z arriba), `ferrous_pathtracer_web/src/description.rs:81` | WebGPU: sí (CPU + uniform). WebGL2: la matemática es CPU; el uniform es compatible | Dos convenciones de ejes (`View` z arriba `lib.rs:32`; BIM/engine Y arriba `camera.rs:66`), dos proyecciones y dos campos de visión (fov_x vs fov_y); no hay una cámara única que rasterice y trace | **Ampliar**: `Camera`/`BimCamera` son la definición única; el trazador recibe un adaptador de la misma cámara (misma proyección, mismo eje y fov) y conserva lente sólo como offset opcional |
| Sombras | `ferrous_renderer/src/resources/shadow.rs:8-50` (mapa 1024² Depth32Float), `passes/world_pass.rs:293-318` (luz fija `-dir*50`, orto ±20), `pipeline/shadow.rs:19`, `pbr.wgsl:342-357` (PCF 3×3, texel `1/2048`); `ferrous_bim/src/renderer/shadow.rs:5-31` (orto ajustada a bounds locales) y `bim_mesh.wgsl:116-137`; pathtracer `trace.wgsl:26-32` (rayo de sol estocástico) | WebGPU: sí en los tres. WebGL2: pathtracer sí (sin mapa de sombras); renderer y BIM no (storage). El mapa profundo con sampler de comparación es WebGPU y GLES3 en wgpu | El renderer tiene cámara de luz fija para UTM y `texel = 1/2048` contra un mapa de 1024; BIM reimplementa sombra con mejor encuadre; el trazador usa rayos (referencia) | **Ampliar**: una sola sombra direccional con encuadre a bounds (concepto BIM) y resolución configurable; en piezas con luz guardada el sol directo viene del atlas y no se recalcula sombra dinámica; el trazador conserva rayos para la referencia PDF |
| Cielo / ambiente / IBL | `ferrous_renderer/src/resources/environment.rs:49-160` (dummy), `:313-716` (`from_hdri` con compute), `assets/shaders/irradiance.wgsl:35`, `prefilter.wgsl:64`, `brdf.wgsl:68`, `skybox.wgsl:54`, `procedural_sky.wgsl:61`; pathtracer `trace.wgsl:11-15` (cielo analítico) y `Look` en `renderer.rs:16-31` | WebGPU: sí. WebGL2: los pases `from_hdri`/irradiance/prefilter/brdf son compute + storage texture (`@compute`, `texture_storage_2d*`), no corren en WebGL2; los shaders de muestreo de cielo sí | Dos cielos (HDRI/procedural del renderer y cielo analítico del trazador) y dos parámetros de exposición/ambiente; falta una descripción común de cielo que alimente IBL y trazador | **Ampliar**: una definición de cielo (sol + gradiente/HDRI) compartida; en raster se usa IBL/prefiltrado existente (o cubemap precomputado en WebGL2); el trazador evalúa la misma función de cielo; el ambiente guardado reemplaza la difusa del IBL cuando hay atlas |
| Transparencia | `ferrous_core/src/scene/material.rs:23-30` (`AlphaMode::Blend`), `passes/world_pass.rs:610-624` (orden atrás-adelante), `passes/prepass.rs:428-433` (excluye transparentes), `pipeline/pbr.rs:87`; BIM no la implementa (`pipelines.rs:36` blend `None`); pathtracer no tiene alfa/transmisión | WebGPU: renderer sí; BIM/pathtracer no. WebGL2: el blending es compatible, pero renderer/BIM no llegan por storage; pathtracer no tiene la función | Falta el bulbo de presiones semitransparente; el trazador no modela transparencia/volumen | **Ampliar**: usar `AlphaMode::Blend` del renderer para el bulbo (overlay no físico, sin sombra ni atlas); componerlo igual en el PDF; no agregar refracción/medio participativo ahora |
| Corte / secciones | `ferrous_bim/src/clip.rs:12-55` (`MAX_CLIP_PLANES=8`, plano local), `renderer/passes.rs:73-125` (stencil + cap), `shaders/bim_cap.wgsl:39-80`; descarte en `bim_mesh.wgsl:88-97`; renderer sólo tiene culling de frustum (`scene/culling.rs:72`, `renderer_api.rs:447`, GPU-driven opcional) y no planos de corte | WebGPU: BIM sí. WebGL2: BIM no por storage; cap usa `frag_depth` (compatible) pero instancias no | El corte es una operación de vista y no participa del atlas; falta definir si la cara cortada ilumina/recibe luz guardada | **Ampliar**: reutilizar el corte con caras rellenas de BIM como operación de vista; no invalida el atlas; las caras de corte se sombrean con sol directo/entorno o se re-calculan si el corte se guarda como geometría |
| Selección | `ferrous_bim/src/id_readback.rs:55-195` (anillo de 3 staging, `Maintain::Poll`, sin `Wait`), `gpu_helpers.rs:81-104` (id buffer `R32Uint`), `shaders/bim_id.wgsl:1-64`, resaltado en `bim_mesh.wgsl:140-146` y `bim_edges.wgsl:145-153`; el renderer sólo tiene picking 2D de GUI | WebGPU: BIM sí. WebGL2: id buffer `R32Uint` y `frag_depth` son compatibles, pero el pase usa instancias storage (`bim_id.wgsl:24`) | El pick sobre caras de corte y sobre el detalle SDF (proxy) no está resuelto; no hay id de pieza si la escena se comparte con el trazador | **Usar/ampliar**: conservar id buffer + lectura asíncrona de BIM; mapear pick 1-based a id de escena; para formas con detalle, pick por proxy o rayo contra el SDF al hacer clic |
| Instancias / lotes | Renderer: `resources/instance_buffer.rs`, `pipeline/layout.rs:146-163` (storage), `instanced.wgsl:18`; BIM: `batch.rs:12-63` (rangos sucios), `gpu_mesh.rs:19-191`, `geometry.rs:197-207` (112 B por instancia), `scene.rs:87-95` (revisión), `examples/bim_bench.rs:69-154` | WebGPU: sí. WebGL2: no, porque ambas rutas leen matrices desde `var<storage>`; `ferrous_gpu/src/context.rs:180-199` lo documenta (WebGL2 carece de storage buffers) | Falta variante sin storage para WebGL2 (instancia por atributos de vértice o textura) y culling del camino por defecto; el renderer sube todo el mundo por cuadro (handoff BIM: 640 KB vs 112 B de BIM) | **Usar/ampliar**: lotes con subida parcial y 112 B de BIM son la base del visor; agregar variante WebGL2 por atributos; llevar la subida parcial al instancia-buffer del renderer para no duplicar |
| Visibilidad (capas) | Pathtracer: `scene.rs:76-95` (`Layers`), `:171-181` (excluye capas del BVH), `renderer.rs:160-169`, web `setLayer` `lib.rs:115`; BIM: `scene.rs:53,309`, `geometry.rs:207` (`FLAG_VISIBLE`), ocultación en `bim_mesh.wgsl:52-61`; renderer: `frame_builder.rs:266` (`element.visible`) | WebGPU: sí. WebGL2: la visibilidad es CPU/estado; BIM/pathtracer shaders según fila | No hay una semántica común de capas para raster + trazador + atlas; ocultar debe converger sin dejar luz vieja | **Usar/ampliar**: una máscara de capas compartida; ocultar quita del raster, del BVH y de la luz; guardar capas y versión en la huella del atlas |
| Antialias | Renderer: `passes/antialiasing_pass.rs:39-340` (FXAA 3.11, SMAA 1x), `assets/shaders/antialiasing.wgsl:94,226-330`, MSAA `renderer_core.rs:2013-2055` y `HdrTexture`; BIM: `pipelines.rs:54` `MultisampleState::default()` (1 sample); pathtracer: jitter por muestra (`trace.wgsl:109-116`) y limpieza (`resolve.wgsl:21-56`) | WebGPU: renderer y pathtracer sí; BIM no tiene AA. WebGL2: FXAA/SMAA son texturas+uniform; pathtracer jitter es compatible; MSAA es compatible; falta probar el pase AA en WebGL2 | El visor BIM no tiene AA; hay dos maneras de AA (muestras del trazador y post del renderer) y el trazador limpia con guía propia | **Ampliar**: reutilizar FXAA/SMAA/MSAA del renderer en el visor; el trazador conserva acumulación/limpieza; unificar criterio visual y probar traducción WebGL2 |
| Exposición / tono | Renderer: `resources/camera.rs:16-27` (`exposure`), `renderer_api.rs:276`, `assets/shaders/post.wgsl:42-66` (ACES + sRGB); BIM: `bim_mesh.wgsl:77-83` (ACES suelto); pathtracer: `Look.exposure` `renderer.rs:26`, `resolve.wgsl:60-64` (ACES + gamma) | WebGPU: sí. WebGL2: el shader post de texturas es compatible; pathtracer sí; BIM shader usa storage (no) | Curva ACES duplicada en tres lugares y exposición distinta (uniform vs `Look.exposure` vs sin uniform en BIM) | **Ampliar**: una función ACES/encode compartida en WGSL y un solo valor de exposición; el renderer la aplica en post; el trazador la usa en `resolve`; el PDF sale con la misma mirada |
| Ritmo de cuadros | Motor: `redraw.rs:98-107` (`RedrawPolicy::Continuous|OnDemand`), `runner/frame.rs:310-311` (`target_fps`), `runner/frame.rs:887-918` (`WaitUntil/Wait`); renderer `frame_builder.rs:772-788` (cache por `scene_dirty`/`prev_view_proj`); BIM `renderer/frame.rs:4-99` (`render_if_dirty`, sombra separada), `renderer.rs:362-388` (`mark_dirty`/selección); pathtracer web `pace.rs:8-38` (`Pace`) y `lib.rs:79-99` | WebGPU: sí. WebGL2: el scheduler es CPU; la política WebGL2 sólo necesita un frame loop | Falta un solo scheduler para vista raster + horneado por tandas de luz; el motor usa Continuous por defecto y BIM/pathtracer cada uno tiene el suyo | **Usar/ampliar**: `RedrawPolicy::OnDemand` del motor + banderas sucias de BIM para la vista; `Pace` del trazador (o presupuesto de ms) sólo para tandas de atlas; 0 % de trabajo al terminar |
| Lectura de imagen / readback | Renderer: `resources/readback.rs:7-85` (`ReadbackFrameManager`, `Maintain::Wait`), `headless.rs:262-427` (`OffscreenTarget`); pathtracer web: `snapshot.rs:8-42` (`resolve` + copy + `Maintain::Wait`); BIM: `id_readback.rs:55-195` (asíncrono con `Maintain::Poll`); examples leen PPM | WebGPU: sí. WebGL2: copy_texture_to_buffer + map_async es compatible en wgpu/WebGL2; `Maintain::Wait` no debe usarse en el event loop web | Faltan snapshots no bloqueantes en navegador para el PDF y leer el atlas (`Rgba16Float`) sin congelar la página | **Usar/ampliar**: patrón de `snapshot.rs`/`readback.rs` con `map_async` + `Poll` (como `id_readback.rs`) para PDF y caché; compartir un único helper de readback asíncrono |
| Web / backend wasm | Pathtracer web: `ferrous_pathtracer_web/src/lib.rs:40-56` (BROWSER_WEBGPU|GL, `downlevel_webgl2_defaults`, features vacías), `Cargo.toml:14-24`; tests `ferrous_pathtracer/tests/shaders.rs:7-19`; motor: `ferrous_engine/src/graphics.rs:666-675` (sólo `BROWSER_WEBGPU` aunque anuncia fallback), `ferrous_gpu/src/context.rs:180-199,237-240`; `ferrous_web/Cargo.toml:8-16` | WebGPU: pathtracer sí; renderer/BIM parcial (storage, targets). WebGL2: pathtracer sí (texturas/uniforms, `EXT_color_buffer_float`); renderer/BIM no (storage); el motor web actual ni siquiera crea instancia GL (`graphics.rs:671`) | El visor no tiene crate web liviano; incluir `ferrous_web` arrastra 25,2 MB de wasm; falta fallback WebGL2 para instancias BIM | **Nuevo mínimo / ampliar**: mantener `ferrous_pathtracer_web` autónomo y crear un front web mínimo de visor sobre BIM+pathtracer (o renderer con features recortadas); corregir fallback WebGL2 y probar ambos backends |

## 2. Duplicados y quién queda

**`ferrous_pathtracer` vs el resto.** El trazador conserva lo que sólo él hace:
BVH (`bvh.rs:9-68`), intersección SDF de detalle (`geometry.wgsl`), acumulación por
muestras, limpieza y lectura de imagen para PDF; también el modo "referencia sin
atlas". Se eliminan o comparten sus copias:
- Formas y materiales cerrados (`scene.rs:9-38,127-165`, `materials.wgsl:3-157`) se
  convierten en registro de formas/materiales de KONCRETA; `PathScene` queda como
  escena compilada para el trazador, no como catálogo del motor.
- Cámara `View` (`lib.rs:23-47`) se vuelve adaptador de la `Camera`/`BimCamera`
  común (una proyección, un fov, un eje). El `View::project` queda como utilidad
  del mismo adaptador.
- BRDF, Fresnel, cielo y tono se toman del módulo WGSL compartido con el
  renderer; el trazador sólo agrega muestreo por importancia/rebotes y la lógica
  de acumulación. `targets.rs:3-6` comparte los formatos (`Rgba32Float`/`Rgba16Float`)
  con el renderer.
- La descripción JSON de `ferrous_pathtracer_web/src/description.rs` se reemplaza
  por la escena única del visor; deja de duplicar el enum de formas.
- Los pases de "mirar con atlas" del borrador (`stage2/shaders/view.wgsl:83-171`)
  **no** son el visor del producto: se descarta esa ruta duplicada del raster.

**`ferrous_renderer` vs `ferrous_bim`.** `ferrous_renderer` queda como dueño único
del sombreado y post: `MaterialDescriptor`, BRDF PBR, IBL/cielo, sombras, AA,
exposición/tono y transparencia. `ferrous_bim` queda como capa de escena/vista BIM
(`BimScene`, lotes con subida parcial, cámara de trabajo, cortes con tapa,
aristas, selección, `render_if_dirty`), pero deja de ser un renderer paralelo:
- `bim_mesh.wgsl:77-139` no mantiene su PBR-lite/ACES: usa el módulo BRDF y tono
  del renderer; `BimMaterial` se compila a `MaterialDescriptor`.
- La sombra BIM (`renderer/shadow.rs:5-31`) aporta el encuadre a bounds; se
  mueve al pase de sombra común y se borra el pipeline/sombra duplicado.
- La cámara de trabajo BIM (`camera.rs:42-350`) es la UI de cámara; se mueve a
  `ferrous_core`/controlador y ambos usan la misma `Camera` y el mismo uniform.
- La subida parcial y los 112 B por instancia (`batch.rs`, `gpu_mesh.rs`) quedan
  como implementación de lotes del visor; el `InstanceBuffer` del renderer la
  adopta para no subir todo el mundo cada cuadro. La variante WebGL2 sin storage
  se agrega una vez en esa capa.

## 3. Diseño

### 3.1 Una sola descripción de escena

Se define una `PieceScene` serializable (JSON con versión y `deny_unknown_fields`),
en metros y con un `LocalOrigin` f64→f32 como el de `ferrous_bim/src/transform.rs:14-50`.
Contiene: `elements[] { id, layer, shape, material, transform }`, `shapes` como
descriptores registrados, `materials` como `MaterialDescriptor` + id de módulo
procedural, cámara, luces/cielo, exposición y ajustes de atlas
(`texels_per_meter`, `max_texels`, `samples`, `max_chart_side`).

El motor expone dos registros, no formas de KONCRETA:
`register_shape(kind)` → `{ genere_malla(params), modulo_wgsl_sdf_y_superficie(params),
charts_del_shape(params), chart_para_punto(hit, p) }`, y `register_material(kind)`
→ `{ parametros_pbr, modulo_wgsl_superficie }`. KONCRETA registra hormigón, madera,
acero, barra corrugada, alambre, losa nervada, rotura, barra doblada y bulbo. El
rasterizador y el trazador compilan **el mismo texto WGSL registrado**; cambia
sólo el arnés (malla/raster vs intersección por rayos).

### 3.2 Forma con detalle: igual en los dos

- Formas simples (caja, cilindro, losa, barra recta) usan una malla generada por
  la misma fórmula/parámetros que el SDF registrado; una prueba automática compara
  distancias y normales muestreadas CPU vs WGSL para impedir que se separen.
- Formas con detalle fino (resaltes de barra, rotura, barra doblada) se dibujan en
  raster con una **malla proxy ajustada** y `frag_depth` trazando el mismo SDF en
  el fragment shader cuando el detalle ocupa más de ~0,7 px; si no, se usa el
  núcleo analítico (cilindro/caja) como en el borrador. Color, `bump`, normal y
  UV de chart se evalúan con el mismo módulo WGSL que el trazador. Así el
  resaltado y la fractura tienen la misma silueta, normal y luz que la referencia
  PDF; la prueba renderiza ambos y compara silueta/RGB contra umbrales escritos.
- El proxy se usa para sombra/corte/selección; el pick sobre detalle puede hacer
  el mismo rayo SDF al hacer clic.

### 3.3 Luz guardada: coordenadas y unidades

- **Frame**: espacio local de la pieza, metros, z arriba (como
  `ferrous_pathtracer/src/lib.rs:32`), origen anclado en `f64`. El renderer (Y
  arriba, `camera.rs:66`) convierte una vez en modelo/vista; al muestrear el
  atlas se lleva punto y normal a ese mismo frame local. Ni cámara ni UTM entran
  en el atlas.
- **Charts**: cada forma registrada define sus charts con 2 texeles de relleno:
  caja = 6 caras; barra/alambre = cilindro desarrollado con costura periódica;
  losa = planos + tiras laterales de nervio; rotura/SDF = proyección o celdas 3D
  con chart propio (decidido por la forma). El atlas empaqueta charts en franjas
  de 1024 con densidad límite y tope de texeles (concepto del borrador,
  `stage2/atlas.rs:20-35,78-100,339-364`).
- **Texeles**: dos texturas `Rgba16Float` separadas, **directa** (sol con
  visibilidad y `cos`) e **indirecta** (cielo + rebotes), en irradiancia lineal y
  **sin albedo del receptor**; el canal de peso/cuenta sirve para validez y
  reinicio. El PBR hace `difusa = albedo/π * (E_directa + E_indirecta)` (con
  `1-metal`) y no suma la difusa ambiental del IBL cuando la luz guardada existe.
- **Huella**: geometría + parámetros de forma + capas + densidad + `max_chart_side`
  + `samples` + versión de shader + frame; si no coincide, se rechaza y recalcula.
  Girar/acercar/desplazar no invalida nada.

### 3.4 Entrada al PBR sin encarecer a quien no la usa

El `MaterialDescriptor` gana un flag `FLAG_STORED_LIGHT` (bit 7 libre en
`resources/material.rs:159-176`) y un id/handle de chart en el slot reservado por
instancia (`BimInstance.params.w`, `geometry.rs:200`) o un atributo paralelo. El
material con luz guardada usa una **variante de pipeline** compilada con
`USE_STORED_LIGHT=true` (mismo WGSL con constante al inicio) y un bind group 4
opcional con atlas directo/indirecto + tabla de charts. La variante por defecto
conserva exactamente los grupos 0-3, el uniform de 96 B y cero binds extra: el
material sin atlas no paga muestras ni bind group. Para el variante con atlas, la
difusa sale del atlas; el especular directo sigue usando el BRDF y el sol/visibilidad
guardada (más sombra dinámica sólo en bordes o piezas no horneadas), evitando
contar dos veces la luz. La variante no usa storage/compute ni filtrado de float,
sólo `textureLoad`/uniforms para poder correr en WebGL2 con
`EXT_color_buffer_float`.

### 3.5 Reflejos

La luz guardada es difusa (irradiancia); el reflejo especular depende de la
cámara y **no** se guarda en el atlas. En raster se reutiliza el prefiltered/BRDF
LUT/cielo del renderer (`pbr.wgsl:404-416`) con la rugosidad del material (las
barras metálicas reflejan el cielo); opcionalmente se agrega SSR o un rayo
especular trazado sólo si la medición muestra ganancia. La imagen final del PDF
usa el trazador completo, que resuelve reflejos reales; se compara contra la vista
con umbral de error, sin duplicar un trazador por cámara en el visor.

### 3.6 Ocultar partes

La máscara de capas es la de `Layers`/`FLAG_VISIBLE`; ocultar una capa la quita
del raster, de las sombras y del BVH del trazador (`pack(visible)`). En el atlas,
los charts ocultos no se leen y los ocultadores desaparecen al recomputar. Para no
dejar luz vieja ni parpadeo: la nueva generación del atlas arranca con peso 0
desde cero mientras la vista muestra la imagen anterior (o un fundido), y se
reemplaza cuando termina; no se confía sólo en el `fs_reset` que conserva RGB con
peso 1 (`stage2/atlas.wgsl:170-176`), porque la influencia vieja decae pero nunca
es exactamente 0. Prueba: ocultar, converger, comparar contra escena recalculada
de cero (RMSE ≤ umbral) y verificar que no hay destello.

### 3.7 Transparencia: bulbo de presiones

El bulbo es una **visualización** de KONCRETA, no geometría física: se registra
como overlay con `AlphaMode::Blend` (isosuperficies o contorno), depth test
encendido, depth write apagado y orden atrás-adelante; no proyecta sombra, no
entra al BVH ni al atlas, así que agregarlo no cambia la luz guardada. En el PDF
se compone el mismo overlay sobre la imagen trazada (color/opacidad y cámara
compartidos). No se pide refracción ni volumen participativo ahora; si el producto
lo exige más adelante se agrega un medio participativo al trazador, no un truco
distinto en raster.

### 3.8 Barras dobladas

Se registra `PolylineBar` (línea central polilínea/arco + radio) una sola vez. El
raster genera la malla de barrido y, en detalle fino, evalúa el SDF de cápsulas
con empalmes redondeados; el trazador intersecta el mismo SDF; los resaltes se
calculan en coordenadas de longitud de arco para que sigan la curva. El chart es
un cilindro desarrollado por longitud de arco × circunferencia, con una sola
costura longitudinal; `chart_para_punto` elige segmento y ángulo. Prueba: una barra
recta debe coincidir con la barra actual; varias curvaturas y radios; chart sin
costura visible; mismo color/luz en raster y trazador.

## 4. Qué se rescata del borrador (`stage2`/`stagews`)

**Se rescata (revisado):** idea de `AtlasConfig` y reducción de densidad por tope
de memoria (`stage2/atlas.rs:20-35,82-100`); empaquetado en estantes con relleno y
tests (`:339-364,390-450`); huella de geometría/versión (`:226-252`); ordenar el
trabajo visible primero (`:180-213`); charts de caja/cilindro/losa y promedio
directo/indirecto sin albedo (`stage2/shaders/atlas.wgsl:128-166`); formato de
caché versionado con magia/tamaño/truncado y tests (`light_cache.rs:3-90`); API
`exportLight`/`importLight` (`stage2/ferrous_pathtracer_web/src/lib.rs:107-121`),
lectura `Rgba16Float` (`light.rs:5-38`, pero cambiar `Maintain::Wait` por async);
test de traducción WGSL→GLSL ES 300 (`tests/shaders.rs:7-19`).

**Se tira o se rehace:** toda la atlas acoplada a `PathScene`/`Prim` y a
KONCRETA: `BOX/BAR/RIBBED`, `solve_front_x`, `ribbed_sdf`, el material piso=6
(`atlas.rs:272-323`, `atlas.wgsl:31-125`, `view.wgsl:6-80`, `chart.wgsl:35-120`);
se reemplaza por la interfaz de charts registrada. Se descarta el camino de
"mirar" del trazador (`view.wgsl:83-171`) como visor. Se rehace la memoria: dos
pares ping-pong de `Rgba16Float` (`atlas_gpu.rs:71-105,210-215`) son 4 texturas
(y ~32 MiB con el tope de 1 M texeles); usar un par/época o bajar el tope por
dispositivo, y no mantener `prim_info`/`chart` en `Rgba32Float` si alcanza
`Rgba16Float`. Se corrige la huella (faltan `max_chart_side`, `samples` y frame);
se corrige `fs_reset`/`request_reset` para que la luz vieja no quede pegada; se
descarta `stagews` (copia sin export/import). El `pkg` del borrador tiene el mismo
wasm (2.677.574 B) que la base: **no fue recompilado**; además el borrador no se
probó en navegador ni en WebGL2, y la llamada `set_atlas(false)` del banco base
(`examples/bench/main.rs:159`) no existe en el `renderer.rs` de esta rama: hay que
corregir el banco al integrar el atlas.

## 5. Peso en la web

| Opción | Qué arrastra | Wasm actual / estimado |
|---|---|---|
| Sólo trazador (`ferrous_pathtracer_web`) | `ferrous_pathtracer` (wgpu, glam, bytemuck) + wasm-bindgen/futures, serde, web-sys canvas; sin GUI/2D/assets | **2.677.574 B** crudo / **951.383 B gzip** (≈0,95 MB; medido en `crates/ferrous_pathtracer_web/demo/pkg/`). El atlas agrega CPU y texto WGSL, sin dependencias nuevas: estimado **+30–100 KB gzip**; medir al compilar |
| Visor mínimo (propuesto: BIM + trazador + wgpu, sin `ferrous_web`) | `ferrous_bim` (wgpu, glam, bytemuck, log, ferrous_gpu, ferrous_core) + pathtracer; sin `ferrous_engine`, `ferrous_2d`, `ferrous_assets`, `ferrous_gui`, `serde_json` de motor | Estimado **1,05–1,30 MB gzip** (wgpu ya está en la base de 0,95 MB; BIM agrega ~1,5k líneas y shaders); verificar con build real |
| Visor sobre `ferrous_renderer` mínimo (`default-features` sin gui/assets/image) | Renderer + ferrous_2d + ferrous_font + lyon, fontmesh, ttf-parser (hoy dependencias incondicionales en `ferrous_renderer/Cargo.toml:12-30`) + wgpu; **requiere recortar features** | Estimado **2–4 MB gzip** si se recorta bien; sin recortar, mucho más. Medir antes de decidir |
| Motor web actual (`ferrous_web`) + trazador | `ferrous_engine`, GUI, assets, 2D, renderer, serde, fern, etc. (`ferrous_web/Cargo.toml:8-16`) | **25.205.063 B** crudo / **6.061.169 B gzip** (≈5,78 MB) + ~0,95 MB del trazador ≈ **6,7 MB gzip**. No usarlo para el visor |

Recomendación: dos artefactos web (`ferrous_pathtracer_web` para PDF/horneado y
un `viewer_web` mínimo) o un crate con feature opcional; cargar el trazador sólo
cuando se pide PDF o luz guardada; no importar `ferrous_web` completo en la pieza.

## 6. Riesgos y qué medir para confirmar cada decisión

- **Ejes/fov**: z arriba en trazador vs Y arriba en renderer/BIM. Medir: `project`
  del mismo punto en raster y trazador ≤ 1 px en 375, 800×450 y 1920×1080; test de
  borde con piezas giradas.
- **Igualdad de detalle raster/trazador**: muestreo CPU vs WGSL del SDF y de la
  normal (error < tolerancia), silueta y RMSE de imagen contra referencia 1024
  pasadas; si el raymarch en fragment baja los fps, medir cuándo conviene malla
  simple y fijar el umbral de píxel.
- **WebGL2**: compilar y correr en Chromium WebGL2 con `EXT_color_buffer_float` y
  en WebGPU; verificar límites (`downlevel_webgl2_defaults`), ausencia de storage
  en visor (atributos de instancia), formatos `Rgba16Float`/`Rgba32Float` y
  `frag_depth`; si WebGL2 falla, documentar WebGPU-only o degradar.
- **Memoria del atlas**: medir bytes GPU reales con tope `max_texels` en móvil y
  escritorio; el borrador da ~32 MiB con 1 M texeles y 16 B/texel; bajar tope o
  densidad si la página falla; medir tamaño de la caché (≈16,8 MB con 1 M texeles
  en dos `Rgba16Float`) y su compresión/IndexedDB.
- **Caché y huella**: pruebas de bytes corruptos, versión, geometría, capas,
  densidad, `max_chart_side`; medir tiempo de export/import y recarga de página.
- **Ocultar/convergencia**: RMSE contra escena fresca en función de pasadas;
  comprobar que no queda sesgo de la luz vieja y que no parpadea al ocultar; si no
  alcanza el umbral, reiniciar desde cero y mostrar fundido.
- **PBR sin costo**: A/B de cuadro y bind groups con material sin/con luz guardada;
  test de que la variante por defecto no referencia el bind group 4; medir tamaño
  de shader/pipeline y tiempo de compilación.
- **Peso web**: compilar y medir crudo/gzip/brotli y tiempo de carga de cada
  artefacto; meta sugerida visor ≤ 1,5 MB gzip; si no se cumple, recortar features.
- **Ritmo y llvmpipe**: medir ms por cuadro con GPU real en el equipo del usuario
  (WebGPU y WebGL2), no extrapolar de llvmpipe; comparar contra otros motores sólo
  con la misma escena/luz allí. Medir tandas de atlas ≤ ~12 ms, movimiento fluido y
  0 % de trabajo en reposo/terminado.
- **Corte, selección y SDF**: pick sobre capas/proxy, contagio de stencil con
  sólidos abiertos, corte que no invalida atlas; medir acierto y ms de pick.
- **Defectos de base a corregir al tocar**: `pbr.wgsl:349` usa `1/2048` con mapa
  1024 (`shadow.rs:17`); la sombra del renderer está centrada en origen
  (`world_pass.rs:308,315`) y no sirve UTM; el banco base llama `set_atlas(false)`
  inexistente (`bench/main.rs:159`); las métricas del motor no incluyen overhead
  del asignador. No escribir que ganamos a otro motor sin esa comparación.

## 7. Etapas chicas (cada una útil para KONCRETA)

| Etapa | Entregable | Prueba | Medición |
|---|---|---|---|
| 1. Escena única y registro | `PieceScene` JSON versionada en frame local z-up; adaptadores a raster y trazador; capas; registro de formas/materiales | Round-trip, rechazo de campos desconocidos, misma caja envolvente y `project` alineado raster/trazador | Bytes y ms de parseo; 1 px de error de proyección |
| 2. Formas y materiales KONCRETA fuera del motor | Registro de hormigón, madera, acero, barra corrugada, alambre, losa nervada, rotura y barra doblada; malla + SDF + WGSL compartido | Muestreo CPU vs WGSL del SDF/normal; barra recta idéntica; traducción WGSL→GLSL ES 300; render headless de zapata y barra doblada | Triángulos por pieza, ms de generación de malla, tamaño WGSL |
| 3. **Primera meta visible: zapata aislada armada con bulbo, girando fluida** | Vista raster con lotes BIM (subida parcial), cámara de trabajo, sombra/IBL básica, corte/selección y bulbo transparente; sin trazador en el bucle de cámara | Captura de zapata + barras + bulbo en 3 ángulos; órbita sin reasignar buffers; pick y corte; test de que el bulbo no altera sombra/luz | ms por cuadro en llvmpipe (comparar 5k/20k del handoff BIM), bytes de subida (112 B por cambio), draw calls, GPU bytes |
| 4. Atlas de luz guardada en el motor | Plan/empaque/huella y charts genéricos; directa/indirecta separadas sin albedo; tope de memoria; orden visible primero | Tests de plan/empaque/huella; convergencia de `formwork` y `slab` contra referencia 1024 (RMSE medio ≤ 4 %, máximo por zona ≤ 12 %); shaders WebGL2 | ms hasta RMSE objetivo, memoria GPU del atlas (con tope), texeles efectivos |
| 5. Entrada al PBR | Flag/bit, bind group 4 opcional, variante de pipeline; difusa desde atlas sin doble conteo; especular/IBL para reflejos | Variante sin atlas bit a bit estable; con atlas iguala al trazador dentro de umbral; prueba de bind groups ausentes sin flag | ms de cuadro sin/con atlas; bytes de shader y bind groups; A/B de GPU |
| 6. Guardar entre visitas | `exportLight`/`importLight`, formato versionado con huella completa, lectura asíncrona; IndexedDB en la página | Tests de corrupción/versión/huella; exportar, recargar e importar; rechazo si no coincide; capas y densidad | Bytes de caché (≈16,8 MB a 1 M texeles), ms de export/import y de recarga |
| 7. Ocultar, converger y PDF | Ocultar capa desde cero + fundido de vista; bulbo excluido de la luz; PDF con trazador completo y overlay compuesto | Ocultar y comparar contra escena fresca; luz sin cambios al agregar bulbo; diferencia vista raster vs PDF por umbral; capturas lado a lado | Pasadas hasta converger, ms de convergencia, RMSE vista vs PDF |
| 8. Web liviana y WebGL2 | `ferrous_pathtracer_web` + `viewer_web` mínimo; variante de instancias sin storage (atributos) y backends WebGPU/WebGL2 | Chromium WebGPU y WebGL2 con `EXT_color_buffer_float`; mismas piezas y capas; tests de traducción de shaders | Wasm crudo/gzip por artefacto, tiempo de carga, fps y memoria en equipos objetivo |
