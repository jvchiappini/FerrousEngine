#!/usr/bin/env python3
"""Mapa de Ferrous Engine, sacado del código.

  python3 mapa/mapa.py            regenera mapa/MAPA.md
  python3 mapa/mapa.py --check    falla si el mapa está viejo, falta un módulo,
                                  aparece una dependencia nueva o una copia nueva
  python3 mapa/mapa.py --baseline acepta el estado actual (solo con revisión)

`modulos.json` lo escribe una persona: qué hace cada módulo y qué se decidió.
`baseline.json` guarda las dependencias y las copias conocidas; solo debe achicarse.
"""
import collections, glob, json, os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HERE = os.path.join(ROOT, "mapa")
CRATE = r"(?:ferrous_\w+|guimaker\w*)"


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def crates():
    found = {}
    for toml in sorted(glob.glob(f"{ROOT}/crates/*/Cargo.toml")):
        folder = os.path.dirname(toml)
        name = os.path.basename(folder)
        text = read(toml)
        tables = re.findall(r"^\[(?:target\.[^\n]*\.)?dependencies\]\n(.*?)(?=^\[|\Z)", text, re.S | re.M)
        deps = set(re.findall(rf"^({CRATE})\s*[=.]", "\n".join(tables), re.M)) - {name}
        files = sorted(glob.glob(f"{folder}/src/**/*.rs", recursive=True))
        code = {f: read(f) for f in files}
        unused = sorted(d for d in deps if not any(re.search(rf"\b{d}\b", c) for c in code.values()))
        found[name] = {"deps": sorted(deps), "unused": unused, "lines": sum(c.count("\n") for c in code.values()), "code": code}
    return found


def repeated_types(found):
    where = collections.defaultdict(set)
    for data in found.values():
        for path, text in data["code"].items():
            for name in re.findall(r"^pub (?:struct|enum|trait) (\w+)", text.split("#[cfg(test)]")[0], re.M):
                where[name].add(os.path.relpath(path, ROOT))
    return {n: sorted(p) for n, p in sorted(where.items()) if len(p) > 1}


def shader_copies():
    """Funciones WGSL con el mismo cuerpo en más de un archivo."""
    where = collections.defaultdict(set)
    paths = glob.glob(f"{ROOT}/assets/**/*.wgsl", recursive=True) + glob.glob(f"{ROOT}/crates/*/src/**/*.wgsl", recursive=True)
    for path in paths:
        text = re.sub(r"//.*", "", read(path))
        for m in re.finditer(r"\bfn (\w+)\s*\([^{]*\{", text):
            end, depth = m.end(), 1
            while depth and end < len(text):
                depth += (text[end] == "{") - (text[end] == "}")
                end += 1
            body = re.sub(r"\s+", "", text[m.end():end])
            if len(body) > 40:
                where[m.group(1), body].add(os.path.relpath(path, ROOT))
    out = {}
    for (name, _), files in sorted(where.items()):
        if len(files) > 1:
            out[name] = sorted(set(out.get(name, [])) | files)
    return out


def render(found, notes, types, shaders):
    used_by = collections.defaultdict(list)
    for name, data in found.items():
        for dep in data["deps"]:
            used_by[dep].append(name)
    short = lambda names: ", ".join(n.replace("ferrous_", "") for n in names) or "—"
    out = ["# Mapa de Ferrous Engine", "", "Generado por `mapa/mapa.py`; no editar a mano. Antes de agregar algo, buscalo acá.", ""]
    for layer in dict.fromkeys(n["capa"] for n in notes.values()):
        out += [f"## {layer}", "", "| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |", "|---|---:|---|---|---|---|"]
        for name, note in notes.items():
            if note["capa"] == layer:
                data = found.get(name)
                size = data["lines"] // 100 * 100 if data else f"rama `{note.get('rama', '?')}`"
                out.append(f"| `{name}` ({note['estado']}) | {size} | {note['hace']} | {note['decision']} | {short(data['deps'] if data else [])} | {short(used_by[name])} |")
        out.append("")
    out += ["## Dependencias declaradas que ningún código usa", ""]
    out += [f"- `{n}`: {', '.join(d['unused'])}" for n, d in found.items() if d["unused"]]
    out += ["", "## Funciones de sombreado copiadas", ""] + [f"- `{n}`: {', '.join(f)}" for n, f in shaders.items()]
    out += ["", "## Tipos públicos con el mismo nombre", "", "El mismo nombre no siempre es una copia; hay que mirarlo.", ""]
    out += [f"- `{n}`: {', '.join(f)}" for n, f in types.items()]
    return "\n".join(out) + "\n"


def main():
    found, types, shaders = crates(), None, shader_copies()
    types = repeated_types(found)
    notes = json.loads(read(f"{HERE}/modulos.json"))
    state = {"dependencias": {n: d["deps"] for n, d in found.items()}, "tipos": types, "sombreado": shaders}
    text = render(found, notes, types, shaders)
    if "--baseline" in sys.argv:
        with open(f"{HERE}/baseline.json", "w", encoding="utf-8") as f:
            f.write(json.dumps(state, indent=1, ensure_ascii=False, sort_keys=True) + "\n")
    if "--check" not in sys.argv:
        with open(f"{HERE}/MAPA.md", "w", encoding="utf-8") as f:
            f.write(text)
        return 0
    known = json.loads(read(f"{HERE}/baseline.json"))
    problems = [f"módulo sin descripción en mapa/modulos.json: {n}" for n in found if n not in notes]
    problems += [f"módulo descrito que ya no existe: {n}" for n, v in notes.items() if n not in found and "rama" not in v]
    for name, data in found.items():
        for dep in set(data["deps"]) - set(known["dependencias"].get(name, [])):
            problems.append(f"dependencia nueva sin revisar: {name} → {dep}")
    for kind, now in (("tipos", types), ("sombreado", shaders)):
        for name, files in now.items():
            for path in set(files) - set(known[kind].get(name, [])):
                problems.append(f"copia nueva ({kind}): {name} en {path}; ya existe en otro lugar")
    if read(f"{HERE}/MAPA.md") != text:
        problems.append("mapa/MAPA.md está viejo: corré python3 mapa/mapa.py")
    print("\n".join(problems) or "mapa: OK")
    return 1 if problems else 0


sys.exit(main())
