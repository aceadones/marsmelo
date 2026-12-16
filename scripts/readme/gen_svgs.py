#!/usr/bin/env python3
"""Generates the small MarsMelo README SVGs: the animated command bar, the divider and the feature icons.

Monochrome on purpose (near-black, charcoal, warm off-white, grays). Text is converted to Inter (OFL) outlines so it
renders the same everywhere. The big pop-out images are HTML scenes rendered to PNG by render.py.

    python3 -m venv .venv && .venv/bin/pip install fonttools brotli
    .venv/bin/python scripts/readme/gen_svgs.py
"""
import os, re
from fontTools.ttLib import TTFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, '..', '..', 'assets', 'readme'))
FD = os.path.join(HERE, 'fonts', 'Inter-%d.woff2')

INK, CHAR, G2, G3, G4, PAPER = '#0E0E0D', '#2A2A28', '#6B6A66', '#A3A19B', '#D6D4CE', '#F2F0EA'
# Tailless, soft-cornered arrowhead (tip up-left)
ARROW = 'M3.4 1.7L23.2 9.5Q25.3 10.4 23.2 11.3L14.8 14.8L11.3 23.2Q10.4 25.3 9.5 23.2L1.7 3.4Q1 1 3.4 1.7Z'
RM = '@media (prefers-reduced-motion:reduce){*{animation:none!important}}'


def num(v):
    v = round(v, 1)
    return str(int(v)) if v == int(v) else str(v)


class Font:
    def __init__(self, w, key):
        f = TTFont(FD % w)
        self.gs = f.getGlyphSet(); self.cmap = f.getBestCmap(); self.upm = f['head'].unitsPerEm
        self.key = key; self.used = {}

    def adv(self, ch):
        return self.gs[self.cmap[ord(ch)]].width

    def gid(self, ch):
        name = self.cmap[ord(ch)]
        i = 'G' + self.key + re.sub(r'[^A-Za-z0-9]', '_', name)
        if i not in self.used:
            pen = SVGPathPen(self.gs, ntos=lambda v: str(round(v)))
            self.gs[name].draw(TransformPen(pen, (1, 0, 0, -1, 0, 0)))
            self.used[i] = pen.getCommands()
        return i

    def defs(self):
        return ''.join('<path id="%s" d="%s"/>' % (k, d) for k, d in self.used.items())

    def width(self, s, size, track=0.0):
        return sum(self.adv(c) for c in s) * size / self.upm + track * size * max(len(s) - 1, 0)

    def run(self, s, size, x, y, anchor='start', track=0.0, attrs=''):
        """<g> of <use> glyphs. Returns (svg, right-edge x after each char, x0, width)."""
        w = self.width(s, size, track)
        x0 = x - (w / 2 if anchor == 'middle' else w if anchor == 'end' else 0)
        k = size / self.upm
        pos = 0.0; uses = []; edges = []
        for c in s:
            if c != ' ':
                uses.append('<use href="#%s" x="%s"/>' % (self.gid(c), num(pos)))
            pos += self.adv(c) + track * self.upm
            edges.append(x0 + (pos - track * self.upm) * k)
        g = '<g transform="translate(%s %s) scale(%s)"%s>%s</g>' % (num(x0), num(y), ('%.5f' % k).rstrip('0'), attrs, ''.join(uses))
        return g, edges, x0, w


def pct(t, D):
    return '%.2f%%' % max(0, min(100, t / D * 100))


def kf_steps(name, D, points):
    return '@keyframes %s{%s}' % (name, ''.join('%s{%s}' % (pct(t, D), c) for t, c in points))


def kf_vis(name, D, spans, fade=0.18):
    pts = ['0%{opacity:0}']
    for a, b in spans:
        pts += ['%s{opacity:0}' % pct(max(a - fade, 0), D), '%s{opacity:1}' % pct(a, D),
                '%s{opacity:1}' % pct(b, D), '%s{opacity:0}' % pct(min(b + fade, D), D)]
    pts.append('100%{opacity:0}')
    return '@keyframes %s{%s}' % (name, ''.join(pts))


PAL = {
    'light': dict(bar='#FFFFFF', edge='rgba(14,14,13,.10)', hi='#FFFFFF', text=INK, caret=INK, wave=G3, kbd=PAPER, kbdT=G2,
                  tile0='#3A3936', tile1=INK, chip='#F2F0EA', chipT=CHAR, shadow='.10'),
    'dark': dict(bar='#1A1A19', edge='rgba(255,255,255,.11)', hi='rgba(255,255,255,.14)', text=PAPER, caret=PAPER, wave=G2, kbd=CHAR, kbdT=G3,
                 tile0='#4A4946', tile1='#1F1F1D', chip=CHAR, chipT=G4, shadow='.55'),
}


# ---------------------------------------------------------------- animated command bar
def typing(mode):
    p = PAL[mode]
    W, H = 960, 96
    F5 = Font(500, 't'); F6 = Font(600, 'u')
    cmds = ["Email Sam that I'm running 10 minutes late", 'open Spotify', 'Every morning at 9, summarise my unread mail']
    per = 6.0; D = per * len(cmds); NEG = 3.2   # NEG: first frame is the first command fully typed
    css = [RM]; body = []
    x, y, size = 92, 56, 22
    for i, c in enumerate(cmds):
        g, edges, x0, w = F5.run(c, size, x, y, 'start', -0.005, ' fill="%s"' % p['text'])
        a = i * per; t0, t1 = a + .35, a + (1.2 if len(c) < 16 else 2.6)
        pts = [(0, 'transform:translateX(0)')] + [(t0 + (t1 - t0) * (j + 1) / len(c), 'transform:translateX(%spx)' % num(e - x0)) for j, e in enumerate(edges)]
        pts.append((a + per - .01, 'transform:translateX(0)'))
        css.append(kf_steps('w%d' % i, D, pts))
        css.append(kf_vis('o%d' % i, D, [(a + .05, a + per - .35)], .2))
        body.append(f'<clipPath id="c{i}"><rect x="{num(x0-2)}" y="20" width="{num(w+8)}" height="50"/></clipPath>'
                    f'<g style="animation:o{i} {D}s linear -{NEG}s infinite" opacity="{1 if i == 0 else 0}"><g clip-path="url(#c{i})">{g}'
                    f'<g style="animation:w{i} {D}s step-end -{NEG}s infinite;transform:translateX({num(w)}px)"><rect x="{num(x0)}" y="22" width="{num(w+8)}" height="46" fill="{p["bar"]}"/>'
                    f'<rect class="caret" x="{num(x0+.5)}" y="33" width="2.2" height="30" rx="1.1" fill="{p["caret"]}"/></g></g></g>')
        if c == 'open Spotify':   # instant commands get a quiet chip once typed
            label = 'Instant · no AI call'
            cg, _, cx0, cw = F6.run(label, 12.5, x + w + 50, 51.5, 'start', 0.01, ' fill="%s"' % p['chipT'])
            css.append(kf_vis('k%d' % i, D, [(t1 + .25, a + per - .35)], .2))
            body.append(f'<g style="animation:k{i} {D}s linear -{NEG}s infinite" opacity="0"><rect x="{num(cx0-30)}" y="32" width="{num(cw+44)}" height="28" rx="14" fill="{p["chip"]}"/>'
                        f'<path d="M{num(cx0-11)} 39.5l-5 7.5h4l-1 6 5-7.5h-4z" fill="{p["chipT"]}"/>{cg}</g>')
    css.append('.caret{animation:bl 1.05s steps(1) infinite}@keyframes bl{50%{opacity:0}}')
    css.append('.wv rect{transform-box:fill-box;transform-origin:center;animation:wv 1.1s ease-in-out infinite}@keyframes wv{0%,100%{transform:scaleY(.4)}50%{transform:scaleY(1)}}')
    kb, *_ = F5.run('Space', 14, W - 52, 51.5, 'middle', 0.0, ' fill="%s"' % p['kbdT'])
    opt = f'<path d="M{W-100} 41.5h5l7 11h5M{W-89} 41.5h6" fill="none" stroke="{p["kbdT"]}" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>'
    wv = ''.join(f'<rect x="{W-176+i*7}" y="{num(46-hgt/2)}" width="3.2" height="{hgt}" rx="1.6" fill="{p["wave"]}" style="animation-delay:-{i*.13:.2f}s"/>' for i, hgt in enumerate([10, 18, 26, 16, 22, 12]))
    aria = "MarsMelo command bar typing: Email Sam that I'm running 10 minutes late; open Spotify (instant, no AI call); Every morning at 9, summarise my unread mail"
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="{aria}">
<style>{''.join(css)}</style>
<defs><linearGradient id="tg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{p['tile0']}"/><stop offset="1" stop-color="{p['tile1']}"/></linearGradient>
<filter id="sh" x="-5%" y="-40%" width="110%" height="200%"><feDropShadow dx="0" dy="6" stdDeviation="7" flood-color="#000" flood-opacity="{p['shadow']}"/></filter>{F5.defs()}{F6.defs()}</defs>
<rect x="8" y="6" width="{W-16}" height="{H-18}" rx="24" fill="{p['bar']}" filter="url(#sh)"/>
<rect x="8.5" y="6.5" width="{W-17}" height="{H-19}" rx="23.5" fill="none" stroke="{p['edge']}"/>
<path d="M32 7h{W-64}" stroke="{p['hi']}" stroke-width="1"/>
<g transform="translate(50 45)"><rect x="-20" y="-20" width="40" height="40" rx="11" fill="url(#tg)"/><rect x="-19.5" y="-19.5" width="39" height="39" rx="10.5" fill="none" stroke="rgba(255,255,255,.14)"/>
<path d="{ARROW}" transform="translate(-8.5 -8.5) scale(.68)" fill="#FFFFFF"/></g>
{''.join(body)}
<g class="wv">{wv}</g>
<rect x="{W-114}" y="29" width="98" height="34" rx="10" fill="{p['kbd']}"/>{opt}{kb}
</svg>'''


# ---------------------------------------------------------------- divider (works on light and dark)
def divider():
    W, H = 1200, 32
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="divider">'
            f'<defs><linearGradient id="l" x1="0" x2="1"><stop offset="0" stop-color="#8A8883" stop-opacity="0"/><stop offset=".5" stop-color="#8A8883" stop-opacity=".55"/>'
            f'<stop offset="1" stop-color="#8A8883" stop-opacity="0"/></linearGradient></defs>'
            f'<rect x="80" y="15.5" width="{W/2-110}" height="1" fill="url(#l)"/><rect x="{W/2+30}" y="15.5" width="{W/2-110}" height="1" fill="url(#l)"/>'
            f'<path d="{ARROW}" transform="translate({W/2-9} 7) scale(.7)" fill="#8A8883"/></svg>')


# ---------------------------------------------------------------- feature icons
GLYPHS = {
    'instant': '<path d="M3 -16L-9 3H0L-3 16L9 -3H0Z"/>',
    'modes': '<rect x="-15" y="-14" width="25" height="20" rx="4"/><path d="M-15 -8h25"/>'
             f'<path d="{ARROW}" transform="translate(0 0) scale(.62)" fill="{PAPER}" stroke="#151514" stroke-width="2.2"/>',
    'pill': '<rect x="-16" y="-8" width="32" height="16" rx="8"/><circle cx="-8" cy="0" r="3" fill="%s" stroke="none"/><path d="M-1 0h10"/>' % PAPER,
    'voice': '<rect x="-6" y="-16" width="12" height="19" rx="6"/><path d="M-11 -3a11 11 0 0 0 22 0M0 8v6M-5 14h10"/>',
    'speak': '<path d="M-14 -5h6l8-7v24l-8-7h-6z"/><path d="M5 -5a7 7 0 0 1 0 10M9.5 -10a13 13 0 0 1 0 20"/>',
    'shield': '<path d="M0 -16l13 5v9c0 9-6 15-13 18-7-3-13-9-13-18v-9z"/><path d="M-6 0l4 4 8-8"/>',
    'learn': '<path d="M-14 -11c5-2 10-1 14 2 4-3 9-4 14-2v21c-5-2-10-1-14 2-4-3-9-4-14-2z"/><path d="M0 -9v21"/>',
    'plug': '<path d="M-6 -16v8M6 -16v8"/><path d="M-11 -8h22v5a11 11 0 0 1-22 0z"/><path d="M0 8v8"/>',
    'update': '<path d="M12.5 -2A12.5 12.5 0 1 1 6 -11"/><path d="M6 -17v6.5h6.5"/><path d="M0 -6v11M-4.5 1L0 5.5 4.5 1"/>',
}


def feature_icon(name, glyph):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64" role="img" aria-label="{name}">'
            '<defs><radialGradient id="g" cx=".3" cy="0" r="1.2"><stop offset="0" stop-color="#3D3C39"/><stop offset=".55" stop-color="#1A1A19"/><stop offset="1" stop-color="#0E0E0D"/></radialGradient></defs>'
            '<rect x="2" y="2" width="60" height="60" rx="17" fill="url(#g)"/>'
            '<rect x="2.5" y="2.5" width="59" height="59" rx="16.5" fill="none" stroke="#FFFFFF" stroke-opacity=".12"/>'
            '<path d="M18 2.6h28" stroke="#FFFFFF" stroke-opacity=".22"/>'
            f'<g transform="translate(32 32)" fill="none" stroke="{PAPER}" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round">{glyph}</g></svg>')


if __name__ == '__main__':
    files = {'typing-dark.svg': typing('dark'), 'typing-light.svg': typing('light'), 'divider.svg': divider()}
    for n, g in GLYPHS.items():
        files['icon-%s.svg' % n] = feature_icon(n, g)
    for n, s in files.items():
        open(os.path.join(OUT, n), 'w').write(s)
        print('%-18s %6d B' % (n, len(s.encode())))
