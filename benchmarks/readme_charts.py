"""Draws the README's charts from `docs/benchmarks.md`.

Run with `python3 benchmarks/readme_charts.py` from anywhere, after
`benchmarks/run.py`. It writes `docs/assets/{speedup,scenarios}-{light,dark}.svg`.
The README's text quotes the same figures and is updated by hand.
"""

from __future__ import annotations

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FONT = "font-family=\"system-ui,-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif\""
HEADLINE = "validation"
LABELS = {
    "plain-json": "Plain JSON",
    "path-param": "Path parameter",
    "query-params": "Query parameters",
    "json-body": "JSON body",
    "response-model": "Response model",
    "headers-cookies": "Headers and cookies",
    "validation": "Validation",
    "http-error": "HTTP error",
}
THEMES = {
    "light": {"bg": "#fffaf6", "edge": "#f0dfd2", "ink": "#1c1917", "soft": "#57534e", "ours": "#d9480f", "theirs": "#a8a29e"},
    "dark": {"bg": "#1a1614", "edge": "#3a302a", "ink": "#fafaf9", "soft": "#b8b0aa", "ours": "#f76b15", "theirs": "#78716c"},
}


def single_core() -> dict[str, tuple[int, int]]:
    """Requests per second of (fastapi-rust, FastAPI) on one core, by scenario."""
    text = (ROOT / "docs" / "benchmarks.md").read_text()
    results = {}
    for section in text.split("\n## Scenario ")[1:]:
        table = section.split("### single-core", 1)[1].split("### all-cores", 1)[0]
        rates = [
            int(re.search(rf"^\| {app} \| ([\d,]+) ", table, re.M)[1].replace(",", ""))
            for app in ("fastapi-rust", "FastAPI")
        ]
        results[section.split("`")[1]] = (rates[0], rates[1])
    return results


def bar(x: float, y: float, width: float, height: float, color: str) -> str:
    """A bar square at the baseline and rounded at its end."""
    r = min(4.0, width / 2)
    return (
        f'<path fill="{color}" d="M{x} {y}h{width - r:.1f}a{r} {r} 0 0 1 {r} {r}'
        f'v{height - 2 * r:.1f}a{r} {r} 0 0 1 -{r} {r}h-{width - r:.1f}z"/>'
    )


def text(x: float, y: float, size: int, color: str, content: str, extra: str = "") -> str:
    return f'<text x="{x}" y="{y}" font-size="{size}" fill="{color}" {extra}>{content}</text>'


def svg(width: int, height: int, theme: dict[str, str], title: str, body: list[str]) -> str:
    return "\n".join([
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" {FONT}>',
        f"<title>{title}</title>",
        f'<rect x="0.5" y="0.5" width="{width - 1}" height="{height - 1}" rx="14" fill="{theme["bg"]}" stroke="{theme["edge"]}"/>',
        *body,
        "</svg>\n",
    ])


def speedup(rates: tuple[int, int], theme: dict[str, str]) -> str:
    ours, theirs = rates
    times = f"{ours / theirs:.0f}x"
    full = 560
    return svg(880, 300, theme, f"{times} the requests per second of FastAPI: {ours:,} against {theirs:,}", [
        text(36, 142, 136, theme["ours"], times, 'font-weight="800" letter-spacing="-6"'),
        text(320, 88, 29, theme["ink"], "the requests per second", 'font-weight="700"'),
        text(320, 126, 29, theme["ink"], "of FastAPI, validation included", 'font-weight="700"'),
        text(150, 200, 17, theme["ink"], "fastapi-rust", 'font-weight="600" text-anchor="end"'),
        bar(166, 180, full, 30, theme["ours"]),
        text(166 + full + 12, 202, 19, theme["ink"], f"{ours:,}", 'font-weight="700"'),
        text(150, 242, 17, theme["ink"], "FastAPI", 'text-anchor="end"'),
        bar(166, 222, full * theirs / ours, 30, theme["theirs"]),
        text(166 + full * theirs / ours + 12, 244, 19, theme["ink"], f"{theirs:,}"),
        text(166, 278, 13, theme["soft"], "Requests per second on one core, two validated query parameters. Higher is better."),
    ])


def scenarios(results: dict[str, tuple[int, int]], theme: dict[str, str]) -> str:
    top, step, left, full = 84, 50, 200, 478
    most = max(ours for ours, _ in results.values())
    body = [
        text(36, 40, 19, theme["ink"], "Requests per second on one core", 'font-weight="700"'),
        f'<rect x="{left}" y="56" width="12" height="12" rx="3" fill="{theme["ours"]}"/>',
        text(left + 18, 67, 13, theme["soft"], "fastapi-rust"),
        f'<rect x="{left + 112}" y="56" width="12" height="12" rx="3" fill="{theme["theirs"]}"/>',
        text(left + 130, 67, 13, theme["soft"], "FastAPI"),
    ]
    ordered = sorted(results.items(), key=lambda item: -item[1][0] / item[1][1])
    for row, (name, (ours, theirs)) in enumerate(ordered):
        y = top + row * step
        body += [
            text(left - 14, y + 22, 15, theme["ink"], LABELS.get(name, name), 'text-anchor="end"'),
            bar(left, y, full * ours / most, 18, theme["ours"]),
            text(left + full * ours / most + 8, y + 14, 13, theme["soft"], f"{ours:,}"),
            bar(left, y + 20, full * theirs / most, 12, theme["theirs"]),
            text(left + full * theirs / most + 8, y + 31, 13, theme["soft"], f"{theirs:,}"),
            text(844, y + 26, 26, theme["ink"], f"{ours / theirs:.1f}x", 'font-weight="800" text-anchor="end"'),
        ]
    return svg(880, top + len(ordered) * step + 12, theme, "fastapi-rust against FastAPI, requests per second in every scenario", body)


def main() -> None:
    results = single_core()
    assets = ROOT / "docs" / "assets"
    assets.mkdir(exist_ok=True)
    for name, theme in THEMES.items():
        (assets / f"speedup-{name}.svg").write_text(speedup(results[HEADLINE], theme))
        (assets / f"scenarios-{name}.svg").write_text(scenarios(results, theme))


if __name__ == "__main__":
    main()
