# Reglas para quien toque Ferrous Engine

1. **Leé `mapa/MAPA.md` antes de escribir código.** Dice qué módulos hay, qué hace
   cada uno, qué se decidió y qué está repetido.
2. **No reimplementes.** Si algo parecido existe, ampliarlo. Un módulo, tipo o
   función nueva se justifica en el informe con lo que se buscó y por qué no sirve.
3. **Capas en un solo sentido:** KONCRETA → visor de obra / paneles → dibujo 2D y 3D
   → luz → formas y materiales → base. El dibujo no depende de los paneles.
4. **El motor es general.** Hormigón, madera, barras, losas y zapatas viven en el
   repositorio de KONCRETA; acá solo se ofrece cómo registrarlos.
5. **Solo lo que KONCRETA necesita ahora**, hecho modular. Hoy: el visor de cada
   elemento (armado, encofrado, bulbo). Después, el mismo visor en el Core Viewer.
   **Web y escritorio con el mismo código:** lo propio de cada uno queda en el módulo
   de entrada (`ferrous_web`, `ferrous_engine`), nunca en dibujo, luz o formas.
6. **Mirar y girar** usa el dibujo 3D existente (`ferrous_renderer`, `ferrous_bim`).
   El trazador (`ferrous_pathtracer`) solo calcula la luz guardada y la imagen final.
7. **Nada más lento ni con peor imagen:** cada cambio de dibujo trae la medición y
   la comparación de antes y después. Sin medición no se afirma una mejora.
8. **Antes de terminar:** `python3 mapa/mapa.py && python3 mapa/mapa.py --check`.
   `mapa/baseline.json` solo puede achicarse; ampliarlo necesita revisión.
9. No se borra un módulo sin aprobación del dueño. Commits sin atribución a IA.
