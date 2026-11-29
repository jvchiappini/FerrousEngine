#!/usr/bin/env python3
"""Render the Phase 9D performance section into both READMEs.

Reads the JSON written by `run_compare.py` (no hand-typed numbers), verifies
that every row has a measured `reason`, and rewrites only the text between:

    <!-- PHASE9D-PERFORMANCE:START -->
    <!-- PHASE9D-PERFORMANCE:END -->

Standard library only. Windows is not required to render existing results.
"""

from __future__ import annotations

import argparse
import json
import math
import statistics
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parent.parent
RESULTS = ROOT / "results"

MARK_START = "<!-- PHASE9D-PERFORMANCE:START -->"
MARK_END = "<!-- PHASE9D-PERFORMANCE:END -->"

MB = 1024 * 1024

TIER_APPS = {
    "vulkan": [
        "guimaker",
        "egui-wgpu",
        "iced",
        "imgui",
        "floor-wgpu23-vulkan",
        "floor-wgpu22-vulkan",
        "floor-wgpu-vulkan",
    ],
    "dx12": [
        "guimaker",
        "egui-wgpu",
        "iced",
        "imgui",
        "floor-wgpu23-dx12",
        "floor-wgpu22-dx12",
        "floor-wgpu-dx12",
    ],
    "gl": ["guimaker", "egui", "slint", "floor-wgpu23-gl", "floor-glow"],
}
TIER_LABEL = {
    "vulkan": "Vulkan / wgpu",
    "dx12": "DX12 / wgpu",
    "gl": "OpenGL",
}
FLOOR_FOR = {
    "guimaker": "floor-wgpu23",
    "egui-wgpu": "floor-wgpu22",
    "iced": "floor-wgpu22",
    "imgui": "floor-wgpu",
    "egui": "floor-glow",
    "slint": "floor-glow",
}
FLOORS = [
    "floor-wgpu23-vulkan",
    "floor-wgpu23-dx12",
    "floor-wgpu23-gl",
    "floor-wgpu22-vulkan",
    "floor-wgpu22-dx12",
    "floor-wgpu22-gl",
    "floor-wgpu-vulkan",
    "floor-wgpu-dx12",
    "floor-wgpu-gl",
    "floor-glow",
]
FLOOR_TIER = {
    "floor-wgpu23-vulkan": "vulkan",
    "floor-wgpu23-dx12": "dx12",
    "floor-wgpu23-gl": "gl",
    "floor-wgpu22-vulkan": "vulkan",
    "floor-wgpu22-dx12": "dx12",
    "floor-wgpu22-gl": "gl",
    "floor-wgpu-vulkan": "vulkan",
    "floor-wgpu-dx12": "dx12",
    "floor-wgpu-gl": "gl",
    "floor-glow": "gl",
}


def floor_name(lib: str, tier: str) -> str | None:
    """The clear-only floor built with this library's own wgpu/glow version."""
    if lib in FLOORS:
        return None
    base = FLOOR_FOR.get(lib)
    if base is None:
        return None
    return base if base == "floor-glow" else f"{base}-{tier}"
LIB_ORDER = ["guimaker", "egui", "egui-wgpu", "iced", "slint", "imgui"]
SCENARIO_ORDER = ["hover_body", "hover_button", "typing", "resize", "menu"]
SCENARIO_LABEL = {
    "hover_body": "Body hover sweep (6 s)",
    "hover_button": "Button hover (6 s)",
    "typing": "Typing at 10 chars/s after a real click (10 s)",
    "resize": "Resize (8 s)",
    "menu": "Open + close a menu (8 s)",
}
REPRODUCE = (
    "python bench/guimaker_compare/run_compare.py --confirmed-host-free --runs 5 "
    "--scenario idle6 --scenario idle30 --scenario hover_body --scenario hover_button "
    "--scenario typing --scenario resize --scenario menu --tier vulkan --tier dx12 "
    "--tier gl --interactive-tier vulkan --write-readme"
)


# ── data loading ─────────────────────────────────────────────────────────────


def load_rows(results_dir: Path) -> tuple[list[dict], str | None]:
    candidates: list[dict] = []
    for path in results_dir.rglob("*-run*.json"):
        if "fonts-default" in path.parts:
            continue  # the equal-font table is the primary one
        try:
            row = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if not isinstance(row, dict):
            continue
        if not all(key in row for key in ("scenario", "tier", "library", "run")):
            continue
        if row.get("reference_only") or "references" in path.parts:
            continue  # a pixel-diff reference, not a measurement
        if row.get("rejected"):
            # Rejected attempts are recorded, never rendered as measurements.
            continue
        if "floor" not in row:
            # Phase 9B/9C rows predate this protocol; never mix them in.
            continue
        candidates.append(row)
    # Each cell (scenario, tier, app) comes from the newest session that
    # measured it. A partial re-measurement therefore replaces only its own
    # cells, the older sessions keep every other cell, and no file is
    # overwritten or deleted.
    newest: dict[tuple[str, str, str], str] = {}
    for row in candidates:
        session = row.get("session_id")
        if not session:
            continue
        key = (row["scenario"], row["tier"], row["library"])
        if session > newest.get(key, ""):
            newest[key] = session
    if not newest:
        return [], None
    rows = [
        row
        for row in candidates
        if row.get("session_id")
        and row["session_id"]
        == newest.get((row["scenario"], row["tier"], row["library"]))
    ]
    return rows, max(newest.values())


def sessions_of(rows: list[dict]) -> list[str]:
    return sorted({row["session_id"] for row in rows if row.get("session_id")})


def load_environment(results_dir: Path, session_id: str | None) -> dict:
    for name in ("environment.json", "fonts-default/environment.json"):
        path = results_dir / name
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if isinstance(data, dict):
            return data
    try:
        summary = json.loads((results_dir / "summary.json").read_text(encoding="utf-8"))
        if isinstance(summary.get("environment"), dict):
            return summary["environment"]
    except (OSError, ValueError):
        pass
    return {}


def load_versions(results_dir: Path, rows: list[dict]) -> dict[str, dict]:
    try:
        data = json.loads((results_dir / "versions.json").read_text(encoding="utf-8"))
        if isinstance(data, dict):
            return data
    except (OSError, ValueError):
        pass
    versions: dict[str, dict] = {}
    for row in rows:
        if isinstance(row.get("versions"), dict):
            versions.setdefault(row["library"], row["versions"])
    return versions


def group(rows: list[dict]) -> dict[tuple[str, str, str], list[dict]]:
    groups: dict[tuple[str, str, str], list[dict]] = {}
    for row in rows:
        key = (row["scenario"], row["tier"], row["library"])
        groups.setdefault(key, []).append(row)
    for entries in groups.values():
        entries.sort(key=lambda item: item.get("run", 0))
    return groups


# ── the one "best" rule and the floor check ─────────────────────────────────

# PROTOCOL.md section 4.1. The same function picks the winner of every
# scenario/tier table and every library's best backend; run_compare.py imports
# it, so the JSON and the README can never disagree.
RANK_KEYS = (
    # (median key, band kind, band): candidates within the band of the lowest
    # value survive to the next key.
    ("presents", "abs", 0.0),
    ("cpu_pct", "abs", 0.05),
    ("startup_ms", "rel", 0.05),
    ("rss_bytes", "rel", 0.01),
    ("gpu_bytes", "rel", 0.01),
)
BEST_RULE = (
    "One rule picks every winner (each scenario/tier table and each library's "
    "best backend), from the candidates' medians: keep the candidates within "
    "the noise band of the lowest value on each key in turn - presents (band "
    "0), CPU % (band 0.05 pp), startup (band 5 %), RSS (band 1 %), GPU memory "
    "(band 1 %). The first sole survivor wins; if several survive every key, "
    "the lowest median startup wins. A missing value never survives a key that "
    "another candidate measured."
)


def rank_medians(entries: list[dict]) -> dict:
    """The medians the rule compares, from one cell's runs."""

    def median(key: str):
        value = triple(entries, key)
        return value[0] if value else None

    frames = frames_triple(entries)
    return {
        "presents": frames[0] if frames else None,
        "cpu_pct": median("idle_cpu_pct"),
        "startup_ms": median("startup_ms"),
        "rss_bytes": median("rss_bytes"),
        "gpu_bytes": median("gpu_bytes"),
    }


def pick_best(candidates: dict[str, dict]) -> str | None:
    """Apply the rule to `{name: rank_medians(...)}`; None when empty."""
    alive = sorted(candidates)
    if not alive:
        return None
    for key, kind, band in RANK_KEYS:
        values = [
            candidates[name][key]
            for name in alive
            if candidates[name].get(key) is not None
        ]
        if not values:
            continue
        low = min(values)
        limit = low + band if kind == "abs" else low * (1.0 + band)
        alive = [
            name
            for name in alive
            if candidates[name].get(key) is not None
            and candidates[name][key] <= limit + 1e-9
        ]
        if len(alive) == 1:
            return alive[0]

    def startup(name: str) -> float:
        value = candidates[name].get("startup_ms")
        return math.inf if value is None else value

    return min(alive, key=lambda name: (startup(name), name))


# The same GUIMaker binary measured 485..520 ms median startup across the
# scenarios of one session (5-7 % apart), so a cell is only rejected when it is
# clearly below its floor, not when it is inside that measured spread.
FLOOR_CHECK_TOLERANCE = 0.10
FLOOR_CHECK_RULE = (
    "No app may start below its own raw-API floor (same tier, same wgpu/glow "
    "version). A cell whose median startup is more than 10 % below the fastest "
    "run of its floor means the app's clock starts too late; it is not a win. "
    "Such a cell is rejected: it is listed here and never enters a table or a "
    "winner. The 10 % is measured, not chosen: the same GUIMaker binary's "
    "median startup spans 485..520 ms across the scenarios of one session. The "
    "floors create instance, window, surface, adapter and device in sequence, "
    "so an engine that overlaps them (GUIMaker's GPU probe thread) may land "
    "inside that band, never far below it."
)


def floor_check(
    groups: dict[tuple[str, str, str], list[dict]],
) -> dict[tuple[str, str, str], str]:
    """Cells that start below their floor, with the measured reason."""
    violations: dict[tuple[str, str, str], str] = {}
    for key, entries in groups.items():
        scenario, tier, lib = key
        floor = floor_name(lib, tier)
        if floor is None:
            continue
        floor_entries = groups.get((scenario, tier, floor)) or groups.get(
            ("idle6", tier, floor)
        )
        app = triple(entries, "startup_ms")
        base = triple(floor_entries or [], "startup_ms")
        if not app or not base:
            continue
        if app[0] < base[1] * (1.0 - FLOOR_CHECK_TOLERANCE):
            external = any(
                entry.get("startup_source") not in (None, "self") for entry in entries
            )
            floor_sessions = sorted(
                {entry.get("session_id") for entry in floor_entries or [] if entry.get("session_id")}
            )
            app_sessions = sorted(
                {entry.get("session_id") for entry in entries if entry.get("session_id")}
            )
            if external:
                cause = (
                    "the app's startup is external (PresentMon) while the floor's "
                    "is its own clock"
                    + (
                        f", measured in another session ({', '.join(floor_sessions)})"
                        if floor_sessions != app_sessions
                        else ""
                    )
                    + "; re-measure the floor in the app's session before comparing"
                )
            else:
                cause = "the app's startup clock starts too late"
            violations[key] = (
                f"median startup {app[0]:.0f} ms is more than 10 % below the "
                f"fastest run of its floor `{floor}` ({base[1]:.0f} ms on {tier}): "
                + cause
            )
    return violations


# Set by render_block so the table renderers can name a rejected cell.
_FLOOR_REJECTS: dict[tuple[str, str, str], str] = {}


def missing_text(key: tuple[str, str, str]) -> str:
    reason = _FLOOR_REJECTS.get(key)
    if reason:
        return f"rejected by the floor check: {reason}."
    return "not measured in this session (no JSON)."


# ── statistics / formatting ──────────────────────────────────────────────────


def triple(entries: list[dict], key: str):
    values = [entry.get(key) for entry in entries if entry.get(key) is not None]
    if not values:
        return None
    return statistics.median(values), min(values), max(values)


def pixel_triple(entries: list[dict]):
    values = []
    for entry in entries:
        diff = entry.get("pixel_diff") or {}
        if diff.get("comparable"):
            values.append(diff.get("changed_pixel_ratio", 0.0))
    if not values:
        return None
    return statistics.median(values), min(values), max(values)


def frames_triple(entries: list[dict]):
    """External presents when PresentMon emitted a row; the app's own count
    otherwise (a single first present while hidden is not captured)."""
    values = []
    for entry in entries:
        # `frames` is the scenario count (the interaction burst on a parked
        # hover); `frames_external` adds the 1-2 startup presents.
        value = entry.get("frames")
        if value is None:
            value = entry.get("frames_external")
        if value is None:
            value = entry.get("frames_self")
        if value is not None:
            values.append(value)
    if not values:
        return None
    return statistics.median(values), min(values), max(values)


def frames_mark(entries: list[dict]) -> str:
    for entry in entries:
        if entry.get("frames_external") is None and entry.get("frames_self") is not None:
            return " †"
    return ""


def frames_text(entries: list[dict]) -> str:
    return fmt_triple(frames_triple(entries), 0, integer=True) + frames_mark(entries)


def frames_delta(entries: list[dict], floor_entries: list[dict]):
    app = frames_triple(entries)
    floor = frames_triple(floor_entries)
    if not app or not floor:
        return None
    return app[0] - floor[0]


def fmt(value, digits: int = 2, scale: float = 1.0) -> str:
    if value is None:
        return "n/a"
    return f"{value / scale:.{digits}f}"


def fmt_triple(value, digits: int = 2, scale: float = 1.0, integer: bool = False) -> str:
    if not value:
        return "n/a"
    median, low, high = value
    if integer:
        return f"{int(round(median)):,} [{int(round(low)):,}..{int(round(high)):,}]"
    return (
        f"{median / scale:.{digits}f} "
        f"[{low / scale:.{digits}f}..{high / scale:.{digits}f}]"
    )


def cell(text: str) -> str:
    return str(text).replace("|", "\\|").replace("\n", " ").strip()


def apps_for(
    groups: dict[tuple[str, str, str], list[dict]], scenario: str, tier: str
) -> list[str]:
    known = list(TIER_APPS[tier])
    extras = sorted(
        {
            lib
            for (group_scenario, group_tier, lib) in groups
            if group_scenario == scenario
            and group_tier == tier
            and lib not in known
        }
    )
    return known + extras


def reason_of(entries: list[dict], key: tuple[str, str, str]) -> str:
    for entry in entries:
        reason = entry.get("reason")
        if reason:
            return reason
    raise SystemExit(
        "missing measured reason for "
        f"{key[0]}/{key[1]}/{key[2]}: run_compare.py must annotate every row"
    )


def winners(groups: dict[tuple[str, str, str], list[dict]]) -> dict[tuple[str, str], str]:
    by_tier: dict[tuple[str, str], dict[str, dict]] = {}
    for (scenario, tier, lib), entries in groups.items():
        if lib in FLOORS:
            continue
        by_tier.setdefault((scenario, tier), {})[lib] = rank_medians(entries)
    result: dict[tuple[str, str], str] = {}
    for key, candidates in by_tier.items():
        best = pick_best(candidates)
        if best is not None:
            result[key] = best
    return result


# ── rendering ────────────────────────────────────────────────────────────────


def render_setup(environment: dict, session_id: str | None) -> list[str]:
    gpus = environment.get("gpus") or []
    if gpus:
        gpu_text = "<br>".join(
            cell(f"{gpu.get('name', 'GPU')} - driver {gpu.get('driver_version') or 'unknown'}")
            for gpu in gpus
        )
    else:
        gpu_text = "unknown"
    refresh = environment.get("display_refresh_hz")
    screen = environment.get("screen_px") or []
    display = f"{screen[0]}x{screen[1]}" if len(screen) == 2 else "unknown"
    if refresh:
        display += f" @ {float(refresh):.0f} Hz"
    panel_note = f"Measured on a {float(refresh):.0f} Hz panel. " if refresh else ""
    lines = [
        "### Measurement setup",
        "",
        "| Field | Value |",
        "|---|---|",
        f"| Measured | {cell(environment.get('measurement_date') or 'unknown')} |",
        f"| Sessions | {cell(session_id or environment.get('session_id') or 'unknown')} |",
        f"| Host | {cell(environment.get('host') or 'unknown')} |",
        f"| OS | {cell(environment.get('os') or 'unknown')} |",
        f"| CPU | {cell(environment.get('cpu') or 'unknown')} |",
        f"| GPU / driver | {gpu_text} |",
        f"| Display | {cell(display)} |",
        f"| Display scale | {fmt(environment.get('dpi_scale'), 2)}x |",
        f"| Python | {cell(environment.get('python') or 'unknown')} |",
        "| Protocol | [PROTOCOL.md]({protocol}) |",
        "| Reproduce | `" + REPRODUCE + "` |",
        "",
        panel_note
        + "All numbers below are **medians over five alternating runs**, with the "
        "range in brackets. Presents and startup come from the OS (PresentMon or "
        "`wpr` ETW), not from the apps. Every row, including rows where GUIMaker "
        "does not win, carries a measured `reason`. Each cell comes from the "
        "newest session that measured it.",
        "",
    ]
    return lines


def render_versions(versions: dict[str, dict], apps: list[str]) -> list[str]:
    lines = ["### Library versions", "", "| App | Versions |", "|---|---|"]
    for app in apps:
        table = versions.get(app) or {}
        text = ", ".join(f"{name} {version}" for name, version in table.items())
        lines.append(f"| `{app}` | {cell(text or 'not recorded')} |")
    lines.append("")
    return lines


def render_tier(
    groups: dict[tuple[str, str, str], list[dict]],
    win: dict[tuple[str, str], str],
    tier: str,
    scenario: str,
    heading: str,
) -> list[str]:
    lines = [f"#### {heading}", ""]
    if scenario == "idle6":
        lines += [
            "| App | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |",
            "|---|---|---|---|---|---|---|---|",
        ]
    else:
        lines += [
            "| App | Tail CPU % | Tail top thread | Presents | Reason |",
            "|---|---|---|---|---|",
        ]
    any_row = False
    for app in apps_for(groups, scenario, tier):
        entries = groups.get((scenario, tier, app))
        label = f"**{app}** (floor)" if app in FLOORS else app
        if not entries:
            note = cell(missing_text((scenario, tier, app)))
            if scenario == "idle6":
                lines.append(
                    f"| {label} | not measured | not measured | not measured | "
                    f"not measured | not measured | not measured | {note} |"
                )
            else:
                lines.append(
                    f"| {label} | not measured | not measured | not measured | {note} |"
                )
            continue
        any_row = True
        reason = reason_of(entries, (scenario, tier, app))
        if scenario == "idle6":
            lines.append(
                "| {app} | {startup} | {cpu} | {frames} | {rss} | {gpu} | {pixels} | {reason} |".format(
                    app=label,
                    startup=fmt_triple(triple(entries, "startup_ms"), 0),
                    cpu=fmt_triple(triple(entries, "idle_cpu_pct"), 2),
                    frames=frames_text(entries),
                    rss=fmt_triple(triple(entries, "rss_bytes"), 1, MB),
                    gpu=fmt_triple(triple(entries, "gpu_bytes"), 1, MB),
                    pixels=fmt_triple(pixel_triple(entries), 2, 0.01),
                    reason=cell(reason),
                )
            )
        else:
            tail_thread = next(
                (
                    entry.get("tail_top_thread")
                    for entry in entries
                    if entry.get("tail_top_thread")
                ),
                "not named",
            )
            lines.append(
                "| {app} | {cpu} | {thread} | {frames} | {reason} |".format(
                    app=label,
                    cpu=fmt_triple(triple(entries, "tail_cpu_pct"), 2),
                    thread=cell(tail_thread),
                    frames=frames_text(entries),
                    reason=cell(reason),
                )
            )
    if not any_row:
        lines.append("| _No measurements in this session._ | | | | | | | |")
    lines.append("")
    return lines


def _delta(entries: list[dict], floor_entries: list[dict], key: str):
    app = triple(entries, key)
    floor = triple(floor_entries, key)
    if not app or not floor:
        return None
    return app[0] - floor[0]


def _fmt_delta(value, digits: int = 1, scale: float = 1.0) -> str:
    if value is None:
        return "n/a"
    return f"{value / scale:+.{digits}f}"


def render_overheads(groups: dict[tuple[str, str, str], list[dict]]) -> list[str]:
    lines = [
        "### Overhead above each library's own API floor (idle 6 s)",
        "",
        "Each app minus the clear-only floor built with the **same wgpu (or glow) "
        "version**. A negative delta is measurement noise, not a win.",
        "",
    ]
    for tier in ("vulkan", "dx12", "gl"):
        apps = [app for app in TIER_APPS[tier] if app not in FLOORS]
        lines += [
            f"#### {TIER_LABEL[tier]}",
            "",
            "| App | Own floor | Δ Startup ms | Δ Idle CPU pp | Δ Presents | Δ RSS MB | Δ GPU MB |",
            "|---|---|---|---|---|---|---|",
        ]
        for app in apps:
            floor = floor_name(app, tier)
            entries = groups.get(("idle6", tier, app))
            floor_entries = groups.get(("idle6", tier, floor or ""))
            if not entries or not floor_entries:
                lines.append(
                    f"| {app} | `{floor}` | not measured | not measured | not measured | "
                    "not measured | not measured |"
                )
                continue
            lines.append(
                "| {app} | `{floor}` | {startup} | {cpu} | {frames} | {rss} | {gpu} |".format(
                    app=app,
                    floor=floor,
                    startup=_fmt_delta(_delta(entries, floor_entries, "startup_ms"), 0),
                    cpu=_fmt_delta(_delta(entries, floor_entries, "idle_cpu_pct"), 2),
                    frames=_fmt_delta(
                        frames_delta(entries, floor_entries), 0
                    ),
                    rss=_fmt_delta(
                        _delta(entries, floor_entries, "rss_bytes"), 1, MB
                    ),
                    gpu=_fmt_delta(
                        _delta(entries, floor_entries, "gpu_bytes"), 1, MB
                    ),
                )
            )
        lines.append("")
    return lines


def render_floors(
    groups: dict[tuple[str, str, str], list[dict]], versions: dict[str, dict]
) -> list[str]:
    lines = [
        "### Raw-API floor (clear only, no UI/text)",
        "",
        "| Floor | Tier | Runtime | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    for floor in FLOORS:
        tier = FLOOR_TIER[floor]
        runtime = ", ".join(
            f"{name} {value}"
            for name, value in (versions.get(floor) or {}).items()
            if name in ("wgpu", "glow")
        )
        entries = groups.get(("idle6", tier, floor))
        if not entries:
            lines.append(
                f"| `{floor}` | {tier} | {runtime} | not measured | not measured | "
                "not measured | not measured | not measured | not measured | not measured in this session. |"
            )
            continue
        lines.append(
            "| `{floor}` | {tier} | {runtime} | {startup} | {cpu} | {frames} | {rss} | {gpu} | {pixels} | {reason} |".format(
                floor=floor,
                tier=tier,
                runtime=runtime,
                startup=fmt_triple(triple(entries, "startup_ms"), 0),
                cpu=fmt_triple(triple(entries, "idle_cpu_pct"), 2),
                frames=frames_text(entries),
                rss=fmt_triple(triple(entries, "rss_bytes"), 1, MB),
                gpu=fmt_triple(triple(entries, "gpu_bytes"), 1, MB),
                pixels=fmt_triple(pixel_triple(entries), 2, 0.01),
                reason=cell(reason_of(entries, ("idle6", tier, floor))),
            )
        )
    lines.append("")
    return lines


def render_best_backend(groups: dict[tuple[str, str, str], list[dict]]) -> list[str]:
    lines = [
        "### Best backend per library on this OS",
        "",
        "Chosen from each library's idle-6 s cells on every measured tier. "
        + BEST_RULE,
        "",
        "| App | Best tier | Idle CPU % | Presents | Startup ms | RSS MB | Reason |",
        "|---|---|---|---|---|---|---|",
    ]
    extras = sorted(
        {lib for (_, _, lib) in groups if lib not in LIB_ORDER and lib not in FLOORS}
    )
    apps = LIB_ORDER + FLOORS + extras
    for app in apps:
        options = {
            tier: groups[("idle6", tier, app)]
            for tier in TIER_APPS
            if groups.get(("idle6", tier, app))
        }
        if not options:
            lines.append(f"| `{app}` | not measured | not measured | not measured | not measured | not measured | not measured. |")
            continue
        tier = pick_best(
            {name: rank_medians(entries) for name, entries in options.items()}
        )
        entries = options[tier]
        measured_tiers = ", ".join(options)
        rejected = [
            name for name in TIER_APPS if ("idle6", name, app) in _FLOOR_REJECTS
        ]
        if app in FLOORS:
            reason = f"floor measured only on {measured_tiers}."
        else:
            reason = (
                f"best of the measured tiers ({measured_tiers}) by the one rule "
                "(PROTOCOL.md section 4.1); chosen from the JSON."
            )
            if rejected:
                reason += (
                    " Not a candidate: "
                    + ", ".join(rejected)
                    + " (rejected by the floor check)."
                )
        lines.append(
            "| `{app}` | {tier} | {cpu} | {frames} | {startup} | {rss} | {reason} |".format(
                app=app,
                tier=tier,
                cpu=fmt_triple(triple(entries, "idle_cpu_pct"), 2),
                frames=frames_text(entries),
                startup=fmt_triple(triple(entries, "startup_ms"), 0),
                rss=fmt_triple(triple(entries, "rss_bytes"), 1, MB),
                reason=cell(reason),
            )
        )
    lines.append("")
    return lines


def render_interactive(
    groups: dict[tuple[str, str, str], list[dict]], rows: list[dict]
) -> list[str]:
    measured = {
        row["tier"] for row in rows if row.get("scenario") in SCENARIO_ORDER
    }
    tier = sorted(measured)[0] if measured else "vulkan"
    lines = [
        f"### Interactive scenarios (tier {tier})",
        "",
        "Every interactive row is listed; no scenario is cherry-picked.",
        "",
    ]
    for scenario in SCENARIO_ORDER:
        present = any(
            (scenario, tier, app) in groups
            for app in apps_for(groups, scenario, tier)
            if app not in FLOORS
        )
        if not present:
            continue
        lines += [f"#### {SCENARIO_LABEL[scenario]}", ""]
        if scenario == "typing":
            lines += [
                "| App | CPU % | Presents | RSS MB | Typing chars | Pixel diff % | Reason |",
                "|---|---|---|---|---|---|---|",
            ]
        else:
            lines += [
                "| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |",
                "|---|---|---|---|---|---|",
            ]
        for app in apps_for(groups, scenario, tier):
            if app in FLOORS:
                continue
            entries = groups.get((scenario, tier, app))
            if not entries:
                note = cell(missing_text((scenario, tier, app)))
                if scenario == "typing":
                    lines.append(
                        f"| {app} | not measured | not measured | not measured | "
                        f"not measured | not measured | {note} |"
                    )
                else:
                    lines.append(
                        f"| {app} | not measured | not measured | not measured | "
                        f"not measured | {note} |"
                    )
                continue
            reason = cell(reason_of(entries, (scenario, tier, app)))
            if scenario == "typing":
                lines.append(
                    "| {app} | {cpu} | {frames} | {rss} | {chars} | {pixels} | {reason} |".format(
                        app=app,
                        cpu=fmt_triple(triple(entries, "idle_cpu_pct"), 2),
                        frames=frames_text(entries),
                        rss=fmt_triple(triple(entries, "rss_bytes"), 1, MB),
                        chars=fmt_triple(triple(entries, "typing_chars"), 0, integer=True),
                        pixels=fmt_triple(pixel_triple(entries), 2, 0.01),
                        reason=reason,
                    )
                )
            else:
                lines.append(
                    "| {app} | {cpu} | {frames} | {rss} | {pixels} | {reason} |".format(
                        app=app,
                        cpu=fmt_triple(triple(entries, "idle_cpu_pct"), 2),
                        frames=frames_text(entries),
                        rss=fmt_triple(triple(entries, "rss_bytes"), 1, MB),
                        pixels=fmt_triple(pixel_triple(entries), 2, 0.01),
                        reason=reason,
                    )
                )
        lines.append("")
    return lines


def render_floor_check(violations: dict[tuple[str, str, str], str]) -> list[str]:
    lines = ["### Floor check", "", FLOOR_CHECK_RULE, ""]
    if not violations:
        lines += ["Every measured cell passes.", ""]
        return lines
    lines += ["| Scenario | Tier | App | Rejected because |", "|---|---|---|---|"]
    for (scenario, tier, lib), reason in sorted(violations.items()):
        lines.append(f"| {scenario} | {tier} | {lib} | {cell(reason)} |")
    lines.append("")
    return lines


def render_block(
    rows: list[dict],
    session_id: str | None,
    environment: dict,
    versions: dict[str, dict],
    protocol_link: str,
) -> str:
    if not rows:
        return (
            "## Performance (Phase 9D)\n\n"
            "Not measured yet; run `" + REPRODUCE + "` "
            "(see [PROTOCOL.md](" + protocol_link + ")) to fill this section.\n"
        )

    groups = group(rows)
    violations = floor_check(groups)
    _FLOOR_REJECTS.clear()
    _FLOOR_REJECTS.update(violations)
    groups = {key: value for key, value in groups.items() if key not in violations}
    win = winners(groups)
    extras = sorted(
        {lib for (_, _, lib) in groups if lib not in LIB_ORDER and lib not in FLOORS}
    )
    apps = LIB_ORDER + FLOORS + extras
    lines: list[str] = ["## Performance (Phase 9D)", ""]
    sessions = ", ".join(f"`{name}`" for name in sessions_of(rows))
    setup = render_setup(environment, sessions or session_id)
    setup = [line.replace("{protocol}", protocol_link) for line in setup]
    lines += setup
    lines += render_versions(versions, apps)

    lines += ["### Per-tier results", ""]
    for tier in ("vulkan", "dx12", "gl"):
        lines += render_tier(
            groups, win, tier, "idle6", f"{TIER_LABEL[tier]} - idle 6 s"
        )
        if any(
            ("idle30", tier, app) in groups
            for app in apps_for(groups, "idle30", tier)
        ):
            lines += render_tier(
                groups,
                win,
                tier,
                "idle30",
                f"{TIER_LABEL[tier]} - idle 30 s tail (top thread named)",
            )

    lines += render_overheads(groups)
    lines += [
        "† PresentMon emitted no per-frame row for a single startup present "
        "presented while the window was still hidden (the engine's first frame, and "
        "the clear-only floors' one present), so those cells show the app's own "
        "frame count; the JSON records `frames_source: self`. The interactive "
        "tables are PresentMon counts.",
        "",
    ]
    lines += render_floors(groups, versions)
    lines += render_floor_check(violations)
    lines += render_best_backend(groups)
    lines += render_interactive(groups, rows)

    missing = [
        app
        for app in apps
        if not any(key[2] == app and key[0] == "idle6" for key in groups)
    ]
    if missing:
        lines += [
            "### Not measured in this session",
            "",
            ", ".join(f"`{app}`" for app in missing)
            + " - no JSON for those apps. Nothing is omitted silently.",
            "",
        ]
    return "\n".join(lines).rstrip() + "\n"


# ── README editing ───────────────────────────────────────────────────────────


def replace_section(path: Path, block: str, check: bool = False) -> bool:
    with path.open("r", encoding="utf-8", newline="") as handle:
        text = handle.read()
    if MARK_START not in text or MARK_END not in text:
        raise SystemExit(f"{path}: missing {MARK_START} / {MARK_END} markers")
    newline = "\r\n" if "\r\n" in text else "\n"
    start = text.index(MARK_START) + len(MARK_START)
    end = text.index(MARK_END, start)
    rendered = block.strip().replace("\n", newline)
    updated = (
        text[:start] + newline + newline + rendered + newline + newline + text[end:]
    )
    changed = updated != text
    if changed and not check:
        # newline="" keeps the rest of the file byte-for-byte; only the marked
        # block changes.
        with path.open("w", encoding="utf-8", newline="") as handle:
            handle.write(updated)
    return changed


def render_and_write(
    results_dir: Path | None = None, repo: Path | None = None, check: bool = False
) -> int:
    results_dir = Path(results_dir) if results_dir else RESULTS
    repo = Path(repo) if repo else REPO
    rows, session_id = load_rows(results_dir)
    environment = load_environment(results_dir, session_id)
    if not environment:
        environment = {}
    dates = sorted(row["measured_at"] for row in rows if row.get("measured_at"))
    if dates:
        environment["measurement_date"] = (
            dates[-1]
            if len(sessions_of(rows)) == 1
            else f"{dates[0]} .. {dates[-1]}"
        )
    versions = load_versions(results_dir, rows)

    targets = [
        (repo / "README.md", "bench/guimaker_compare/PROTOCOL.md"),
        (
            repo / "crates" / "guimaker" / "README.md",
            "../../bench/guimaker_compare/PROTOCOL.md",
        ),
    ]
    changed = False
    for path, link in targets:
        block = render_block(rows, session_id, environment, versions, link)
        file_changed = replace_section(path, block, check=check)
        changed = file_changed or changed
        if check:
            state = "would update" if file_changed else "unchanged"
        else:
            state = "updated" if file_changed else "unchanged"
        print(f"{path}: {state}")
    if not rows:
        print(
            f"No Phase 9D results in {results_dir}; wrote the not-measured placeholder.",
            file=sys.stderr,
        )
    if check and changed:
        return 1
    return 0


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Render the Phase 9D README section")
    parser.add_argument("--results", type=Path, default=RESULTS)
    parser.add_argument("--repo", type=Path, default=REPO)
    parser.add_argument(
        "--check",
        action="store_true",
        help="exit 1 if either README would change; write nothing",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    return render_and_write(args.results, args.repo, check=args.check)


if __name__ == "__main__":
    sys.exit(main())
