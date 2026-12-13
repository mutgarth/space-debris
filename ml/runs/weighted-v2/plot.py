"""Plot paired seed-42 learning curves from the archived study."""
from pathlib import Path
import json

root = Path(__file__).resolve().parent
svg = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 860 445" role="img">',
       '<title>Validation loss and safe recovery by weighting strategy</title>',
       '<rect width="860" height="445" fill="#fafbfd"/>',
       '<g font-family="system-ui,sans-serif" font-size="13" fill="#233445">']


def text(x, y, value, color='#233445', anchor='start', size=13):
    svg.append(f'<text x="{x}" y="{y}" fill="{color}" text-anchor="{anchor}" font-size="{size}">{value}</text>')


text(30, 28, 'Cargo v2   /   Seed 42', size=18)
text(273, 28, 'Training loss', '#116c65')
text(410, 28, 'Development loss', '#4557ae')
text(580, 28, 'Safe suggested', '#116c65')
text(718, 28, 'Unsafe + uncertain', '#b44338')
for i, arm in enumerate(('standard', 'weighted')):
    curve = json.loads((root / f'curve-{arm}-42.json').read_text())
    left = 60 + 415*i
    text(left, 62, arm.capitalize(), size=17)
    for y, limit in [(98, 1), (280, 1)]:
        text(left, y-10, 'Unweighted cross-entropy' if y == 98 else 'Share suggested on development at 0.5')
        for f in (0, .5, 1):
            height = y+120*(1-f)
            svg.append(f'<path d="M{left} {height}h350" stroke="#dae1e9"/>')
            text(left-7, height+5, f'{f:g}' if y == 98 else f'{f:.0%}', anchor='end')
        for step in (0, 250, 500, 750, 1000):
            text(left+step*.35, y+139, step, anchor='middle')
        for j in (0, 1):
            color = '#116c65' if not j else ('#4557ae' if y == 98 else '#b44338')
            points = []
            for point in curve:
                counts = point['dev']['suggested']
                if y == 98:
                    value = point[('train', 'dev')[j]]['loss']
                else:
                    value = ((counts['unsafe'] + counts['uncertain'])/360 if j else counts['safe']/24)
                if not 0 <= value <= limit:
                    raise ValueError('axis range exceeded')
                points.append(f"{left+point['step']*.35:.1f},{y+120*(1-value):.2f}")
            dash = 'stroke-dasharray="6 3"' if j else ''
            svg.append(f'<polyline points="{" ".join(points)}" fill="none" stroke="{color}" stroke-width="2.5" {dash}/>')
text(430, 440, 'Full-batch updates', anchor='middle')
svg.append('</g></svg>')
(root / 'learning.svg').write_text('\n'.join(svg))
