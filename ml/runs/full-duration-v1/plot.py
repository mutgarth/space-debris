"""Render the archived seed 42 curves using only Python's standard library."""
import json
from pathlib import Path

folder = Path(__file__).resolve().parent
curve = json.loads((folder / 'curve-42.json').read_text())
svg = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 780 470" role="img">',
       '<title>Both losses fell as the train to development gap grew</title>',
       '<rect width="780" height="470" fill="#f9fafc"/>',
       '<g font-family="system-ui, sans-serif" font-size="14" fill="#243348">']


def label(x, y, text, color='#243348', anchor='start'):
    svg.append(f'<text x="{x}" y="{y}" fill="{color}" text-anchor="{anchor}">{text}</text>')


for top, title, maximum, lines in [
    (62, 'Cross-entropy loss', 0.9, [('train', '#167b65'), ('dev', '#384bb3')]),
    (286, 'Suggestions on development cases at 0.5', 50,
     [('safe', '#167b65'), ('unsafe', '#af3044'), ('uncertain', '#9e5a08')])]:
    label(65, top - 26, title)
    for fraction in (0, 0.5, 1):
        y = top + 135 * (1 - fraction)
        svg.append(f'<path d="M65 {y}H725" stroke="#d7dfe9"/>')
        label(55, y + 5, f'{fraction * maximum:g}', anchor='end')
    for step in range(0, 1001, 200):
        label(65 + step * 0.66, top + 155, step, anchor='middle')
    for i, (name, color) in enumerate(lines):
        label(468 + i * 87, top - 26, name.capitalize(), color)
        points = []
        for point in curve:
            value = point[name]['loss'] if name in ('train', 'dev') else point['dev']['suggested'][name]
            points.append(f"{65 + point['step'] * 0.66:.1f},{top + 135 * (1 - value / maximum):.2f}")
        dash = 'stroke-dasharray="6 4"' if name in ('dev', 'uncertain') else ''
        svg.append(f'<polyline fill="none" stroke="{color}" stroke-width="3" {dash} points="{" ".join(points)}"/>')
label(395, 463, 'Training updates', anchor='middle')
svg.append('</g></svg>')
(folder / 'learning.svg').write_text('\n'.join(svg))
