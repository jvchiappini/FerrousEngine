Fonts embedded in the engine.

- `Roboto-Regular.ttf`: the UI face (Roboto 1.00000, 2011, Apache License 2.0).
- `Roboto-UI.ttf`: the same face plus bold, italic and mono letters at
  private-use code points, for emphasis inside a paragraph. Its regular glyphs,
  metrics and kerning are those of `Roboto-Regular.ttf`. `build_ui_font.py`
  builds it and lists the sources; to add a face, add a row to `FACES` there and
  a variant to `guimaker::text::TextFace`.
