#!/usr/bin/env python3
"""Generates the MarsMelo README SVGs. Text is converted to Inter (OFL) outlines so it renders the same everywhere."""
import os, re
from fontTools.ttLib import TTFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen

OUT = '/Users/xo/NLL/MarsMelo/assets/readme'
FD = '/Users/xo/Repo/ayurA/app/node_modules/@fontsource/inter/files/inter-latin-%d-normal.woff'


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
        """<g> of <use> glyphs. Returns (svg, list of right-edge x after each char)."""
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

    def path(self, s, size, x, y, anchor='middle', track=0.0):
        """Single absolute path for a run (for clip paths / gradients)."""
        w = self.width(s, size, track)
        x0 = x - (w / 2 if anchor == 'middle' else w if anchor == 'end' else 0)
        k = size / self.upm; pos = 0.0; ds = []
        for c in s:
            if c != ' ':
                pen = SVGPathPen(self.gs, ntos=lambda v: num(v))
                self.gs[self.cmap[ord(c)]].draw(TransformPen(pen, (k, 0, 0, -k, x0 + pos * k, y)))
                ds.append(pen.getCommands())
            pos += self.adv(c) + track * self.upm
        return ''.join(ds), x0, w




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


RM = '@media (prefers-reduced-motion:reduce){*{animation:none!important}}'
# Tailless, soft-cornered arrowhead (tip up-left)
ARROW = 'M3.4 1.7L23.2 9.5Q25.3 10.4 23.2 11.3L14.8 14.8L11.3 23.2Q10.4 25.3 9.5 23.2L1.7 3.4Q1 1 3.4 1.7Z'
NAVY = '#0B2A5B'

PAL = {
    'light': dict(bg0='#ffffff', bg1='#cfe6ff', ink=NAVY, ink2='#3e5d8a', ink3='#7f98bb', line='#d9e8f9',
                  card='#ffffff', card2='#f2f8ff', dot='#5aa8ff', bar='#ffffff', barT=NAVY, pill='#eaf4ff',
                  toast=NAVY, toastT='#ffffff', btn0='#7dbcff', btn1='#3d8ef0',
                  w0='#9fd0ff', w1='#4a9cf7', w2='#1f5fc4', w3='#7cc0ff', glow='.20',
                  blobs=[('#ffffff', .95), ('#e7defe', .85), ('#ffe6d6', .75), ('#bfe0ff', .9)], tl=['#d4e4f7', '#c3d8f1', '#b1cbeb']),
    'dark': dict(bg0='#14407f', bg1='#041029', ink='#eaf4ff', ink2='#a9c6ec', ink3='#6c8dbd', line='#1f3f78',
                 card='#0b2250', card2='#0f2b60', dot='#9ccbff', bar='#0f2b60', barT='#eaf4ff', pill='#173a78',
                 toast='#eaf4ff', toastT=NAVY, btn0='#7dbcff', btn1='#3d8ef0',
                 w0='#ffffff', w1='#cfe6ff', w2='#5aa8ff', w3='#bfe0ff', glow='.55',
                 blobs=[('#2a63b8', .55), ('#4b3c9a', .45), ('#7a4d73', .32), ('#1b4f9a', .6)], tl=['#2c4f8c', '#244480', '#1d3a73']),
}

CLOUD_CSS = ('.aura{animation:aura 10s ease-in-out infinite}'
             '@keyframes aura{0%,100%{transform:rotate(0) scale(1)}25%{transform:rotate(25deg) scale(1.08,1.02)}'
             '50%{transform:rotate(0) scale(1.03,1.1)}75%{transform:rotate(-25deg) scale(1.1,1.04)}}'
             '.fl{animation:fl 4.6s ease-in-out infinite}@keyframes fl{0%,100%{transform:translateY(0)}50%{transform:translateY(-3px)}}')


def cloud_defs(blur=4.5):
    return ('<filter id="ab" x="-150%%" y="-150%%" width="400%%" height="400%%"><feGaussianBlur stdDeviation="%s"/></filter>'
            '<radialGradient id="cg" gradientUnits="userSpaceOnUse" cx="-3" cy="-4" r="24"><stop offset="0" stop-color="#ffffff"/>'
            '<stop offset=".45" stop-color="#eef7ff"/><stop offset=".8" stop-color="#bfe0ff"/><stop offset="1" stop-color="#9ccbff"/></radialGradient>'
            '<linearGradient id="iri" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#5aa8ff"/><stop offset=".55" stop-color="#a98bff"/>'
            '<stop offset="1" stop-color="#ffb99a"/></linearGradient>') % blur


def pointer(s=1.0, pulse=None, D=None, neg=0):
    """MarsMelo pointer: navy tailless arrowhead floating in a puffy glass marshmallow-cloud halo."""
    pet = [(0, -9), (8.6, -2.8), (5.3, 7.3), (-5.3, 7.3), (-8.6, -2.8)]
    rr = [9.5, 9, 9.8, 8.8, 9.2]
    glow = ''.join('<circle cx="%s" cy="%s" r="%s"/>' % (x * 1.05, y * 1.05, r + 2.5) for (x, y), r in zip(pet, rr))
    body = ''.join('<circle cx="%s" cy="%s" r="%s"/>' % (x, y, r) for (x, y), r in zip(pet, rr)) + '<circle r="10.5"/>'
    ps = ' style="animation:%s %ss ease-out -%ss infinite"' % (pulse, D, neg) if pulse else ''
    return ('<g transform="scale(%s)"><g class="fl"><g transform="translate(10 10)"><g%s><g class="aura">'
            '<g filter="url(#ab)" fill="#a98bff" opacity=".75">%s<circle cx="8" cy="7" r="7" fill="#ffb99a"/></g>'
            '<g fill="url(#cg)" opacity=".94">%s</g>'
            '<ellipse cx="-6" cy="-8" rx="5" ry="3" fill="#fff" opacity=".9" transform="rotate(-30 -6 -8)"/></g></g></g>'
            '<path d="%s" fill="%s" stroke="#ffffff" stroke-width="1.6" stroke-linejoin="round"/></g></g>') % (s, ps, glow, body, ARROW, NAVY)


def tile_defs():
    return ('<linearGradient id="ic" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#cfe6ff"/></linearGradient>'
            '<linearGradient id="mm" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset=".55" stop-color="#eef6ff"/><stop offset="1" stop-color="#b6d8ff"/></linearGradient>')


def app_icon(x, y, s):
    return ('<g transform="translate(%s %s) scale(%s)"><rect x="-60" y="-60" width="120" height="120" rx="30" fill="url(#ic)"/>'
            '<rect x="-59.25" y="-59.25" width="118.5" height="118.5" rx="29.3" fill="none" stroke="#9ccbff" stroke-width="1.5"/>'
            '<rect x="-38" y="-24" width="76" height="50" rx="22" fill="url(#mm)" stroke="#9ccbff" stroke-width="1.5"/>'
            '<rect x="-29" y="-19" width="56" height="12" rx="6" fill="#fff"/>'
            '<path d="%s" transform="translate(13 5) scale(1.15)" fill="%s" stroke="#fff" stroke-width="2.2" stroke-linejoin="round"/></g>') % (num(x), num(y), s, ARROW, NAVY)


def backdrop(p, W, H, mode, rx=28, blur=42):
    """Airy sky: gradient, drifting blurred cloud blobs, faint dot grid, hairline frame."""
    pos = [(.18, .18, .32, .30), (.82, .22, .30, .28), (.70, .86, .34, .26), (.22, .84, .28, .24)]
    blobs = ''.join('<ellipse class="dr%d" cx="%s" cy="%s" rx="%s" ry="%s" fill="%s" opacity="%s"/>' % (i, num(W * a), num(H * b), num(W * c), num(H * d), col, op)
                    for i, ((a, b, c, d), (col, op)) in enumerate(zip(pos, p['blobs'])))
    css = ''.join('.dr%d{animation:dr%d %ss ease-in-out infinite}@keyframes dr%d{0%%,100%%{transform:translate(0,0)}50%%{transform:translate(%spx,%spx)}}'
                  % (i, i, 13 + i * 3, i, dx, dy) for i, (dx, dy) in enumerate([(40, 18), (-36, 22), (-30, -20), (34, -16)]))
    defs = (f'<radialGradient id="bg" cx="50%" cy="38%" r="75%"><stop offset="0" stop-color="{p["bg0"]}"/><stop offset="1" stop-color="{p["bg1"]}"/></radialGradient>'
            f'<filter id="bb" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="{blur}"/></filter>'
            f'<radialGradient id="vg" cx="50%" cy="45%" r="60%"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#000"/></radialGradient>'
            f'<mask id="fade"><rect width="{W}" height="{H}" fill="url(#vg)"/></mask>'
            f'<pattern id="dots" width="26" height="26" patternUnits="userSpaceOnUse"><circle cx="13" cy="13" r="1" fill="{p["dot"]}" fill-opacity="{".35" if mode == "light" else ".22"}"/></pattern>'
            f'<clipPath id="rc"><rect width="{W}" height="{H}" rx="{rx}"/></clipPath>')
    svg = (f'<g clip-path="url(#rc)"><rect width="{W}" height="{H}" fill="url(#bg)"/><g filter="url(#bb)">{blobs}</g>'
           f'<rect width="{W}" height="{H}" fill="url(#dots)" mask="url(#fade)"/></g>'
           f'<rect x=".75" y=".75" width="{W-1.5}" height="{H-1.5}" rx="{rx-.7}" fill="none" stroke="{"#ffffff" if mode == "light" else "#9ccbff"}" stroke-opacity="{".9" if mode == "light" else ".18"}" stroke-width="1.5"/>')
    return defs, svg, css


# ---------------------------------------------------------------- hero
def hero(mode):
    p = PAL[mode]
    W, H, D = 1280, 600, 9.0
    F9, F8, F5, F6 = Font(900, 'a'), Font(800, 'b'), Font(500, 'c'), Font(600, 'd')
    wsize, wy = 196, 372
    wd, wx0, ww = F9.path('MarsMelo', wsize, W / 2, wy, track=-0.052)
    top, bot = wy - wsize * 0.74, wy + 8
    mid = wy - wsize * 0.36
    tag, *_ = F8.run('Say it. Your Mac does it.', 38, W / 2, 452, 'middle', -0.02, ' fill="%s"' % p['ink'])
    sub, *_ = F5.run('A free, open-source Mac agent that works your apps by voice or text, with its own cursor.', 18.5, W / 2, 492, 'middle', 0, ' fill="%s"' % p['ink2'])
    lab_l, *_ = F6.run('NEXTLAYER LABS', 12.5, 56, 62, 'start', 0.22, ' fill="%s"' % p['ink3'])
    lab_r, *_ = F6.run('FREE  ·  OPEN SOURCE  ·  MIT', 12.5, W - 56, 62, 'end', 0.22, ' fill="%s"' % p['ink3'])
    lab_b, *_ = F6.run('RUST  ·  TAURI 2  ·  MACOS', 12.5, W / 2, H - 44, 'middle', 0.22, ' fill="%s"' % p['ink3'])
    ax, *_ = F6.run('AXStaticText', 12, wx0 - 6, top - 30, 'start', 0.04, ' fill="%s"' % p['ink'])
    tx, ty = wx0 + ww - 22, wy - 14
    bx0, by0, bx1, by1 = wx0 - 22, top - 20, wx0 + ww + 22, bot + 20
    L = 26
    br = (f'M{bx0} {by0+L}V{by0}H{bx0+L}M{bx1-L} {by0}H{bx1}V{by0+L}M{bx1} {by1-L}V{by1}H{bx1-L}M{bx0+L} {by1}H{bx0}V{by1-L}')
    C = 2.9
    bd_defs, bd_svg, bd_css = backdrop(p, W, H, mode)
    T = dict(D=D, neg=C + 0.25, tx=num(tx), ty=num(ty), a=pct(C - .12, D), b=pct(C, D), b2=pct(C + .05, D), c=pct(C + .16, D),
             c2=pct(C + .3, D), d=pct(6.6, D), r1=pct(C + .9, D), r2=pct(C + 1.25, D), e=pct(6.3, D), f=pct(6.8, D),
             g=pct(C + 1.6, D), cx=num((bx0 + bx1) / 2), cy=num((by0 + by1) / 2))
    css = RM + CLOUD_CSS + bd_css + '''
.cur{animation:cur %(D)ss linear -%(neg)ss infinite;transform:translate(%(tx)spx,%(ty)spx)}
@keyframes cur{0%%{transform:translate(1360px,700px);animation-timing-function:cubic-bezier(.3,.1,.15,1)}
%(a)s{transform:translate(%(tx)spx,%(ty)spx) scale(1);animation-timing-function:ease}
%(b)s{transform:translate(%(tx)spx,%(ty)spx) scale(.82);animation-timing-function:ease}
%(c)s{transform:translate(%(tx)spx,%(ty)spx) scale(1)}
%(d)s{transform:translate(%(tx)spx,%(ty)spx);animation-timing-function:cubic-bezier(.5,0,.8,.4)}
100%%{transform:translate(1360px,760px)}}
@keyframes ap{0%%,%(b)s{transform:scale(1)}%(c2)s{transform:scale(1.9)}%(r1)s,100%%{transform:scale(1)}}
.rp{transform-box:fill-box;transform-origin:center;opacity:0;animation:rp %(D)ss ease-out -%(neg)ss infinite}
.rp2{animation-name:rp2}
@keyframes rp{0%%,%(b)s{transform:scale(.15);opacity:0}%(b2)s{opacity:.95}%(r1)s,100%%{transform:scale(1);opacity:0}}
@keyframes rp2{0%%,%(c)s{transform:scale(.15);opacity:0}%(c2)s{opacity:.6}%(r2)s,100%%{transform:scale(1.25);opacity:0}}
.br{animation:br %(D)ss ease-out -%(neg)ss infinite;transform-origin:%(cx)spx %(cy)spx}
@keyframes br{0%%,%(b)s{opacity:0;transform:scale(1.04)}%(c)s,%(e)s{opacity:1;transform:scale(1)}%(f)s,100%%{opacity:0;transform:scale(1)}}
.sh{animation:sh %(D)ss cubic-bezier(.45,0,.25,1) -%(neg)ss infinite}
@keyframes sh{0%%,%(c)s{transform:translateX(-420px)}%(g)s,100%%{transform:translateX(1700px)}}
.idle{animation:idle 6s ease-in-out infinite}@keyframes idle{0%%,100%%{transform:translateX(-380px)}50%%{transform:translateX(1500px)}}
''' % T
    shadow = '#0b2a5b' if mode == 'light' else '#000000'
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="MarsMelo by NextLayer Labs. Say it. Your Mac does it.">
<style>{css}</style>
<defs>{bd_defs}
<linearGradient id="wm" x1="0" y1="{num(top)}" x2="0" y2="{num(bot)}" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="{p['w0']}"/><stop offset=".5" stop-color="{p['w1']}"/><stop offset=".53" stop-color="{p['w2']}"/><stop offset="1" stop-color="{p['w3']}"/></linearGradient>
<linearGradient id="gl" x1="0" y1="{num(top)}" x2="0" y2="{num(mid)}" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#fff" stop-opacity=".85"/><stop offset="1" stop-color="#fff" stop-opacity=".05"/></linearGradient>
<linearGradient id="shg" x1="0" x2="1"><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset=".5" stop-color="#fff" stop-opacity=".95"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient>
<clipPath id="wc"><path d="{wd}"/></clipPath>
<clipPath id="top"><rect x="0" y="0" width="{W}" height="{num(mid)}"/></clipPath>
<filter id="ws" x="-10%" y="-20%" width="120%" height="160%"><feDropShadow dx="0" dy="14" stdDeviation="16" flood-color="{shadow}" flood-opacity="{p['glow']}"/></filter>
{tile_defs()}{cloud_defs()}
{F8.defs()}{F5.defs()}{F6.defs()}
</defs>
{bd_svg}
{lab_l}{lab_r}{lab_b}
{app_icon(W/2, 112, 0.62)}
<path d="{wd}" fill="url(#wm)" filter="url(#ws)"/>
<g clip-path="url(#top)"><path d="{wd}" fill="url(#gl)"/></g>
<path d="{wd}" fill="none" stroke="#ffffff" stroke-opacity="{'.9' if mode == 'light' else '.35'}" stroke-width="1.4"/>
<g clip-path="url(#wc)"><g transform="skewX(-18)"><rect class="sh" x="0" y="{num(top - 30)}" width="240" height="{num(bot - top + 80)}" fill="url(#shg)"/></g></g>
<g class="br"><path d="{br}" fill="none" stroke="#5aa8ff" stroke-width="3" stroke-linecap="round"/>
<rect x="{num(bx0)}" y="{num(top - 50)}" width="{num(F6.width('AXStaticText', 12, .04) + 22)}" height="24" rx="8" fill="{p['pill']}" stroke="#5aa8ff" stroke-opacity=".6"/>
<g transform="translate(5 0)">{ax}</g></g>
{tag}{sub}
<circle class="rp" cx="{num(tx)}" cy="{num(ty)}" r="62" fill="none" stroke="url(#iri)" stroke-width="3"/>
<circle class="rp rp2" cx="{num(tx)}" cy="{num(ty)}" r="62" fill="none" stroke="url(#iri)" stroke-width="1.5"/>
<g class="cur">{pointer(1.55, 'ap', D, C + 0.25)}</g>
</svg>'''
    return svg


# ---------------------------------------------------------------- demo (the money shot)
def demo(mode):
    p = PAL[mode]
    W, H, D = 1280, 760, 17.0
    F5, F7 = Font(500, 'm'), Font(700, 'n')
    bd_defs, bd_svg, bd_css = backdrop(p, W, H, mode)
    css = [RM, CLOUD_CSS, bd_css]
    body = [bd_svg]
    wx, wy, ww, wh = 150, 170, 980, 540
    bar_x, bar_y, bar_w, bar_h = 240, 56, 800, 72
    rows = {'to': wy + 96, 'sub': wy + 152, 'b1': wy + 232, 'b2': wy + 272, 'b3': wy + 330}
    fx = wx + 140
    MONEY = 12.25

    def typed(name, font, text, size, x, y, t0, t1, fill, bg, hold_caret=None):
        g, edges, x0, w = font.run(text, size, x, y, 'start', 0, ' fill="%s"' % fill)
        n = len(text)
        pts = [(0, 'transform:translateX(0)')]
        for i, e in enumerate(edges):
            pts.append((t0 + (t1 - t0) * (i + 1) / n, 'transform:translateX(%spx)' % num(e - x0)))
        pts.append((D - 0.5, 'transform:translateX(0)'))
        css.append(kf_steps('w' + name, D, pts))
        css.append(kf_vis('k' + name, D, [(t0 - 0.25, hold_caret or t1 + 0.5)], 0.01))
        cap = size * 1.25
        s = (f'<clipPath id="c{name}"><rect x="{num(x0 - 2)}" y="{num(y - cap * .85)}" width="{num(w + 8)}" height="{num(cap * 1.1)}"/></clipPath>'
             f'<g clip-path="url(#c{name})">{g}<g style="animation:w{name} {D}s step-end -{MONEY}s infinite;transform:translateX({num(w)}px)">'
             f'<rect x="{num(x0)}" y="{num(y - cap * .85)}" width="{num(w + 8)}" height="{num(cap * 1.1)}" fill="{bg}"/>'
             f'<rect style="animation:k{name} {D}s linear -{MONEY}s infinite" opacity="0" x="{num(x0 + .5)}" y="{num(y - size * .82)}" width="2.2" height="{num(size * 1.02)}" rx="1" fill="#5aa8ff"/>'
             '</g></g>')
        return s, x0 + w

    def vis(name, spans, inner, base=0, fade=0.18):
        css.append(kf_vis(name, D, spans, fade))
        return f'<g style="animation:{name} {D}s linear -{MONEY}s infinite" opacity="{base}">{inner}</g>'

    def lbl(font, s, size, x, y, fill, anchor='start', track=0, op=None):
        a = ' fill="%s"' % fill + (' opacity="%s"' % op if op else '')
        return font.run(s, size, x, y, anchor, track, a)[0]

    T = dict(cmd=(0.5, 2.6), look=(2.8, 3.7), to=(4.55, 4.95), sub=(5.95, 7.0), b1=(8.0, 8.35), b2=(8.45, 10.5),
             b3=(10.55, 10.95), send=11.65, cd=11.85, sent=14.85, end=16.3)
    # window (frosted glass chrome, solid content)
    body.append(f'<g filter="url(#sh)"><rect x="{wx}" y="{wy}" width="{ww}" height="{wh}" rx="18" fill="{p["card"]}"/></g>'
                f'<path d="M{wx} {wy+18}a18 18 0 0 1 18-18h{ww-36}a18 18 0 0 1 18 18v34h-{ww}z" fill="{p["card2"]}"/>'
                f'<line x1="{wx}" y1="{wy+52}" x2="{wx+ww}" y2="{wy+52}" stroke="{p["line"]}"/>'
                f'<rect x="{wx+.75}" y="{wy+.75}" width="{ww-1.5}" height="{wh-1.5}" rx="17.3" fill="none" stroke="{"#ffffff" if mode == "light" else "#9ccbff"}" stroke-opacity="{".9" if mode == "light" else ".2"}" stroke-width="1.5"/>')
    for i, c in enumerate(p['tl']):
        body.append(f'<circle cx="{wx+24+i*20}" cy="{wy+26}" r="6.5" fill="{c}"/>')
    body.append(lbl(F7, 'New Message', 15, wx + ww / 2, wy + 31, p['ink2'], 'middle'))
    sbx, sby = wx + ww - 120, wy + 11
    body.append(f'<rect x="{sbx}" y="{sby}" width="98" height="31" rx="10" fill="url(#btn)"/><rect x="{sbx+.5}" y="{sby+.5}" width="97" height="30" rx="9.5" fill="none" stroke="#fff" stroke-opacity=".45"/>'
                f'<path d="M{sbx+18} {sby+8.5}l16 7-16 7 3-7z" fill="#fff"/>' + lbl(F7, 'Send', 14, sbx + 62, sby + 20.5, '#ffffff', 'middle'))
    for k, name in (('to', 'To:'), ('sub', 'Subject:')):
        body.append(lbl(F5, name, 17, wx + 32, rows[k], p['ink3']))
        body.append(f'<line x1="{wx+28}" y1="{rows[k]+20}" x2="{wx+ww-28}" y2="{rows[k]+20}" stroke="{p["line"]}"/>')
    for k, f_, txt, sz, x in (('to', F5, 'Sam', 17, fx), ('sub', F7, 'Running 10 minutes late', 17, fx), ('b1', F5, 'Hi Sam,', 19, wx + 32),
                              ('b2', F5, "I'm running about 10 minutes late. See you soon.", 19, wx + 32), ('b3', F5, 'Thanks!', 19, wx + 32)):
        body.append(typed(k, f_, txt, sz, x, rows[k], *T[k], p['ink'], p['card'])[0])
    # focus rings
    for i, (k, a, b, h) in enumerate([('to', T['to'][0] - .5, T['to'][1] + .3, 36), ('sub', T['sub'][0] - .5, T['sub'][1] + .3, 36),
                                      ('b1', T['b1'][0] - .5, T['b3'][1] + .3, 140)]):
        x0 = fx - 12 if k != 'b1' else wx + 20
        body.append(vis('f%d' % i, [(a, b)], f'<rect x="{x0}" y="{rows[k] - 25}" width="{(wx + ww - 20) - x0}" height="{h}" rx="10" fill="#5aa8ff" fill-opacity=".06" stroke="#5aa8ff" stroke-opacity=".7" stroke-width="1.5"/>', fade=0.12))
    # look sweep
    css.append('@keyframes axs{0%%,%s{opacity:0;transform:translateY(0)}%s{opacity:1}%s{opacity:1;transform:translateY(%spx)}%s,100%%{opacity:0;transform:translateY(%spx)}}'
               % (pct(T['look'][0], D), pct(T['look'][0] + .1, D), pct(T['look'][1] - .1, D), wh - 70, pct(T['look'][1], D), wh - 70))
    body.append(f'<g clip-path="url(#wclip)"><rect style="animation:axs {D}s ease-in-out -{MONEY}s infinite" opacity="0" x="{wx}" y="{wy+52}" width="{ww}" height="18" fill="url(#axg)"/></g>')
    # toast
    tw, th = 400, 64
    tx0, ty0 = wx + ww / 2 - tw / 2, wy + wh - 104
    R = 15; circ = 2 * 3.14159 * R
    css.append('@keyframes ring{0%%,%s{stroke-dashoffset:0}%s{stroke-dashoffset:%s}100%%{stroke-dashoffset:%s}}' % (pct(T['cd'], D), pct(T['sent'], D), num(circ), num(circ)))
    digits = ''.join(vis('d%d' % i, [(T['cd'] + (3 - i) * 1.0 + (0.12 if i == 3 else 0), T['cd'] + (4 - i) * 1.0 - 0.06)],
                         lbl(F7, str(i), 16, tx0 + 42, ty0 + 38, p['toastT'], 'middle'), base=1 if i == 3 else 0, fade=0.05) for i in (3, 2, 1))
    sending = (f'<circle cx="{tx0+42}" cy="{ty0+32}" r="{R}" fill="none" stroke="{p["toastT"]}" stroke-opacity=".2" stroke-width="3"/>'
               f'<circle style="animation:ring {D}s linear -{MONEY}s infinite;stroke-dashoffset:{num(circ*.08)}" cx="{tx0+42}" cy="{ty0+32}" r="{R}" fill="none" stroke="#5aa8ff" stroke-width="3" stroke-linecap="round" stroke-dasharray="{num(circ)}" transform="rotate(-90 {tx0+42} {ty0+32})"/>'
               + digits + lbl(F7, 'Sending in 3…', 17, tx0 + 74, ty0 + 30, p['toastT'])
               + lbl(F5, 'Esc Esc stops everything', 13, tx0 + 74, ty0 + 49, p['toastT'], op='.6'))
    cbx = tx0 + tw - 112
    cancel = (f'<rect x="{cbx}" y="{ty0+16}" width="96" height="32" rx="11" fill="{p["toastT"]}" fill-opacity=".1" stroke="{p["toastT"]}" stroke-opacity=".3"/>'
              + lbl(F7, 'Cancel', 14, cbx + 48, ty0 + 37, p['toastT'], 'middle'))
    sent = (f'<circle cx="{tx0+42}" cy="{ty0+32}" r="{R}" fill="#5aa8ff"/><path d="M{tx0+35} {ty0+32}l5 5 9-10" fill="none" stroke="#fff" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>'
            + lbl(F7, 'Sent', 17, tx0 + 74, ty0 + 30, p['toastT']) + lbl(F5, 'You watched every step', 13, tx0 + 74, ty0 + 49, p['toastT'], op='.6'))
    # Make the "3" in the title follow the countdown: hide static 3 by drawing digit groups separately
    sending = sending.replace(lbl(F7, 'Sending in 3…', 17, tx0 + 74, ty0 + 30, p['toastT']), lbl(F7, 'Sending to Sam…', 17, tx0 + 74, ty0 + 30, p['toastT']))
    css.append('@keyframes toast{0%%,%s{opacity:0;transform:translateY(16px)}%s,%s{opacity:1;transform:none}%s,100%%{opacity:0;transform:translateY(8px)}}'
               % (pct(T['send'] + .05, D), pct(T['send'] + .35, D), pct(T['end'] - .4, D), pct(T['end'], D)))
    body.append(f'<g style="animation:toast {D}s cubic-bezier(.2,.8,.2,1) -{MONEY}s infinite">'
                f'<g filter="url(#sh)"><rect x="{tx0}" y="{ty0}" width="{tw}" height="{th}" rx="22" fill="{p["toast"]}"/></g>'
                + vis('ts', [(T['send'], T['sent'] - 0.05)], sending + cancel, base=1, fade=0.12)
                + vis('tn', [(T['sent'] + 0.08, T['end'])], sent, fade=0.12) + '</g>')
    # command bar
    body.append(f'<g filter="url(#sh)"><rect x="{bar_x}" y="{bar_y}" width="{bar_w}" height="{bar_h}" rx="24" fill="{p["bar"]}"/></g>'
                f'<rect x="{bar_x+.75}" y="{bar_y+.75}" width="{bar_w-1.5}" height="{bar_h-1.5}" rx="23.3" fill="none" stroke="url(#iri)" stroke-opacity=".7" stroke-width="1.5"/>')
    body.append(f'<g transform="translate({bar_x+38} {bar_y+36})"><rect x="-18" y="-18" width="36" height="36" rx="11" fill="url(#ic)" stroke="#9ccbff"/>'
                f'<rect x="-11" y="-7" width="22" height="14.5" rx="6.5" fill="url(#mm)" stroke="#9ccbff" stroke-width=".8"/><path d="{ARROW}" transform="translate(3 1) scale(.42)" fill="{NAVY}" stroke="#fff" stroke-width="2.2" stroke-linejoin="round"/></g>')
    s, cmd_end = typed('cmd', F5, "Email Sam that I'm running 10 minutes late", 21, bar_x + 74, bar_y + 44, *T['cmd'], p['barT'], p['bar'], hold_caret=T['look'][0])
    body.append(s)
    phases = [('Listening', 0.0, T['cmd'][1]), ('Looking', T['look'][0] - .15, T['look'][1]), ('Typing', T['look'][1] + .05, T['send'] - .25),
              ('Waiting for you', T['send'], T['sent'] - .05), ('Done', T['sent'] + 0.05, T['end'])]
    px1 = bar_x + bar_w - 22
    for i, (name, a, b) in enumerate(phases):
        pw = F7.width(name, 13.5, 0.02) + 40
        inner = (f'<rect x="{num(px1 - pw)}" y="{bar_y+21}" width="{num(pw)}" height="30" rx="15" fill="{p["pill"]}" stroke="#5aa8ff" stroke-opacity=".35"/>'
                 f'<circle cx="{num(px1 - pw + 17)}" cy="{bar_y+36}" r="4" fill="#5aa8ff"/>'
                 + lbl(F7, name, 13.5, px1 - pw + 28, bar_y + 41, p['barT'], track=0.02))
        body.append(vis('ph%d' % i, [(a, b)], inner, base=1 if name == 'Waiting for you' else 0, fade=0.1))
    # cursor & clicks
    sendc = (sbx + 84, sby + 23)
    to_p, sub_p, b_p = (fx + 40, rows['to'] - 6), (fx + 200, rows['sub'] - 6), (wx + 260, rows['b1'] + 10)
    pts = [(0, (1180, 820), 1), (T['look'][1] - .3, (cmd_end + 6, bar_y + 52), 1),
           (T['to'][0] - .3, to_p, 1), (T['to'][0] - .15, to_p, .82), (T['to'][0], to_p, 1),
           (T['sub'][0] - .45, sub_p, 1), (T['sub'][0] - .3, sub_p, .82), (T['sub'][0] - .15, sub_p, 1),
           (T['b1'][0] - .45, b_p, 1), (T['b1'][0] - .3, b_p, .82), (T['b1'][0] - .15, b_p, 1),
           (T['send'] - .4, sendc, 1), (T['send'] - .2, sendc, .82), (T['send'] - .05, sendc, 1),
           (T['sent'] + .6, sendc, 1), (D, (1180, 820), 1)]
    css.append('@keyframes cur{%s}' % ''.join('%s{transform:translate(%spx,%spx) scale(%s);animation-timing-function:cubic-bezier(.45,0,.2,1)}' % (pct(t, D), num(x), num(y), sc) for t, (x, y), sc in pts))
    clicks = [(*to_p, T['to'][0] - .15), (*sub_p, T['sub'][0] - .3), (*b_p, T['b1'][0] - .3), (*sendc, T['send'] - .2)]
    pk = ['0%{transform:scale(1)}']
    for i, (x, y, t) in enumerate(clicks):
        css.append('@keyframes r%d{0%%,%s{transform:scale(.1);opacity:0}%s{opacity:.9}%s,100%%{transform:scale(1);opacity:0}}' % (i, pct(t, D), pct(t + .04, D), pct(t + .7, D)))
        body.append(f'<circle style="animation:r{i} {D}s ease-out -{MONEY}s infinite;transform-box:fill-box;transform-origin:center" opacity="0" cx="{num(x)}" cy="{num(y)}" r="36" fill="none" stroke="url(#iri)" stroke-width="2.5"/>')
        pk += ['%s{transform:scale(1)}' % pct(t, D), '%s{transform:scale(1.8)}' % pct(t + .18, D), '%s{transform:scale(1)}' % pct(t + .75, D)]
    css.append('@keyframes ap{%s100%%{transform:scale(1)}}' % ''.join(pk))
    body.append(f'<g style="animation:cur {D}s linear -{MONEY}s infinite;transform:translate({num(sendc[0])}px,{num(sendc[1])}px)">{pointer(1.2, "ap", D, MONEY)}</g>')
    shadow = '#0b2a5b' if mode == 'light' else '#000'
    defs = (bd_defs + f'<linearGradient id="axg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#5aa8ff" stop-opacity="0"/><stop offset="1" stop-color="#5aa8ff" stop-opacity=".35"/></linearGradient>'
            f'<linearGradient id="btn" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p["btn0"]}"/><stop offset="1" stop-color="{p["btn1"]}"/></linearGradient>'
            f'<clipPath id="wclip"><rect x="{wx}" y="{wy+52}" width="{ww}" height="{wh-52}"/></clipPath>'
            f'<filter id="sh" x="-20%" y="-20%" width="140%" height="160%"><feDropShadow dx="0" dy="18" stdDeviation="22" flood-color="{shadow}" flood-opacity="{".16" if mode == "light" else ".55"}"/></filter>'
            + tile_defs() + cloud_defs() + F5.defs() + F7.defs())
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" '
            f'aria-label="Demo: MarsMelo is asked to email Sam, glides its cursor through Mail, types the message, then waits on a Sending in 3 countdown you can cancel.">'
            f'<style>{"".join(css)}</style><defs>{defs}</defs>{"".join(body)}</svg>')


# ---------------------------------------------------------------- typing bar
def typing(mode):
    p = PAL[mode]
    W, H = 960, 96
    F5, F7 = Font(500, 't'), Font(700, 'u')
    cmds = ["Email Sam that I'm running 10 minutes late", 'Find the cheapest flight to Goa in Safari', 'Every morning at 9, summarise my unread mail']
    per = 6.0; D = per * len(cmds); NEG = 3.2
    css = [RM]; body = []
    x, y, size = 92, 56, 22
    for i, c in enumerate(cmds):
        g, edges, x0, w = F5.run(c, size, x, y, 'start', 0, ' fill="%s"' % p['barT'])
        a = i * per; t0, t1 = a + .35, a + 2.6
        pts = [(0, 'transform:translateX(0)')] + [(t0 + (t1 - t0) * (j + 1) / len(c), 'transform:translateX(%spx)' % num(e - x0)) for j, e in enumerate(edges)]
        pts.append((a + per - .01, 'transform:translateX(0)'))
        css.append(kf_steps('w%d' % i, D, pts))
        css.append(kf_vis('o%d' % i, D, [(a + .05, a + per - .35)], .2))
        body.append(f'<clipPath id="c{i}"><rect x="{num(x0-2)}" y="20" width="{num(w+8)}" height="50"/></clipPath>'
                    f'<g style="animation:o{i} {D}s linear -{NEG}s infinite" opacity="{1 if i == 0 else 0}"><g clip-path="url(#c{i})">{g}'
                    f'<g style="animation:w{i} {D}s step-end -{NEG}s infinite;transform:translateX({num(w)}px)"><rect x="{num(x0)}" y="22" width="{num(w+8)}" height="46" fill="{p["bar"]}"/>'
                    f'<rect class="caret" x="{num(x0+.5)}" y="33" width="2.4" height="30" rx="1.2" fill="#5aa8ff"/></g></g></g>')
    css.append('.caret{animation:bl 1.05s steps(1) infinite}@keyframes bl{50%{opacity:0}}')
    css.append('.wv rect{transform-box:fill-box;transform-origin:center;animation:wv 1.1s ease-in-out infinite}@keyframes wv{0%,100%{transform:scaleY(.35)}50%{transform:scaleY(1)}}')
    kb, *_ = F7.run('Space', 14, W - 56, 51, 'middle', 0.02, ' fill="%s"' % p['ink2'])
    kb = f'<path d="M{W-102} 41h5l7 11h5M{W-91} 41h6" fill="none" stroke="{p["ink2"]}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>' + kb
    wv = ''.join(f'<rect x="{W-178+i*7}" y="{48-hgt/2}" width="3.2" height="{hgt}" rx="1.6" fill="url(#iri)" style="animation-delay:-{i*.13:.2f}s"/>' for i, hgt in enumerate([10, 18, 26, 16, 22, 12]))
    shadow = '#0b2a5b' if mode == 'light' else '#000'
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="MarsMelo command bar typing: Email Sam that I'm running 10 minutes late; Find the cheapest flight to Goa in Safari; Every morning at 9, summarise my unread mail">
<style>{''.join(css)}</style>
<defs>{tile_defs()}{cloud_defs()}<filter id="sh" x="-5%" y="-30%" width="110%" height="180%"><feDropShadow dx="0" dy="6" stdDeviation="7" flood-color="{shadow}" flood-opacity="{'.12' if mode == 'light' else '.5'}"/></filter>{F5.defs()}{F7.defs()}</defs>
<g filter="url(#sh)"><rect x="8" y="6" width="{W-16}" height="{H-16}" rx="26" fill="{p['bar']}"/></g>
<rect x="8.75" y="6.75" width="{W-17.5}" height="{H-17.5}" rx="25.3" fill="none" stroke="url(#iri)" stroke-opacity=".75" stroke-width="1.5"/>
<g transform="translate(50 46)"><rect x="-20" y="-20" width="40" height="40" rx="12" fill="url(#ic)" stroke="#9ccbff"/>
<rect x="-12.5" y="-8" width="25" height="16.5" rx="7.5" fill="url(#mm)" stroke="#9ccbff" stroke-width=".8"/><path d="{ARROW}" transform="translate(3.5 1.5) scale(.46)" fill="{NAVY}" stroke="#fff" stroke-width="2.2" stroke-linejoin="round"/></g>
{''.join(body)}
<g class="wv">{wv}</g>
<rect x="{W-120}" y="28" width="104" height="36" rx="11" fill="{p['pill']}" stroke="#9ccbff" stroke-opacity=".6"/>{kb}
</svg>'''


# ---------------------------------------------------------------- flow
def flow(mode):
    p = PAL[mode]
    W, H, D = 1200, 250, 10.0
    F7, F5 = Font(700, 'f'), Font(500, 'g')
    steps = [('You ask', 'voice or text'), ('It looks', 'reads the front window'), ('It acts', 'glides, clicks, types'), ('You stay in control', 'risky steps wait for you')]
    xs = [150, 450, 750, 1050]; cy = 96
    icons = ['<rect x="-7" y="-17" width="14" height="22" rx="7"/><path d="M-13 -2a13 13 0 0 0 26 0M0 11v6"/>',
             '<path d="M-17 0c5-9 11-13 17-13s12 4 17 13c-5 9-11 13-17 13S-12 9-17 0z"/><circle r="5"/>',
             None,
             '<path d="M0 -17l14 5v9c0 9-6 15-14 19-8-4-14-10-14-19v-9z"/><path d="M-6 0l4 4 8-8"/>']
    L = 2 * 3.1416 * 52; NEG = 6.2
    bd_defs, bd_svg, bd_css = backdrop(p, W, H, mode, 24, 30)
    css = [RM, CLOUD_CSS, bd_css, '@keyframes trv{0%%{transform:translateX(0)}%s,100%%{transform:translateX(900px)}}' % pct(7.5, D),
           '@keyframes ln{0%%{stroke-dashoffset:900}%s,100%%{stroke-dashoffset:0}}' % pct(7.5, D),
           '@keyframes rg{0%%,%s{opacity:0;stroke-dashoffset:0}%s{opacity:1}%s{opacity:1;stroke-dashoffset:%s}100%%{opacity:0;stroke-dashoffset:%s}}' % (pct(7.4, D), pct(7.6, D), pct(9.7, D), num(L), num(L))]
    body = [bd_svg, f'<line x1="{xs[0]}" y1="{cy}" x2="{xs[-1]}" y2="{cy}" stroke="{p["ink3"]}" stroke-opacity=".6" stroke-width="2" stroke-dasharray="1 9" stroke-linecap="round"/>',
            f'<line style="animation:ln {D}s cubic-bezier(.6,0,.4,1) -{NEG}s infinite;stroke-dashoffset:0" x1="{xs[0]}" y1="{cy}" x2="{xs[-1]}" y2="{cy}" stroke="url(#iri)" stroke-width="2.5" stroke-dasharray="900" stroke-linecap="round"/>']
    for i, (x, (t, s)) in enumerate(zip(xs, steps)):
        a = i * 2.5
        css.append('@keyframes n%d{0%%,%s{opacity:0}%s,%s{opacity:1}%s,100%%{opacity:0}}' % (i, pct(max(a - .01, 0), D), pct(a + .2, D), pct(9.4, D), pct(9.9, D)))
        ic = (f'<g transform="translate(-13 -13)">{pointer(1.15)}</g>' if icons[i] is None else
              f'<g fill="none" stroke="{p["ink"]}" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round">{icons[i]}</g>')
        body.append(f'<g transform="translate({x} {cy})"><circle r="40" fill="{p["card"]}" stroke="{p["line"]}" stroke-width="1.5"/>'
                    f'<circle r="40" fill="none" stroke="#5aa8ff" stroke-width="2.5" style="animation:n{i} {D}s ease-out -{NEG}s infinite"/>{ic}</g>')
        body.append(F5.run('0%d' % (i + 1), 12, x, cy + 70, 'middle', .2, ' fill="%s"' % p['ink3'])[0])
        body.append(F7.run(t, 19, x, cy + 96, 'middle', -.01, ' fill="%s"' % p['ink'])[0])
        body.append(F5.run(s, 14, x, cy + 120, 'middle', 0, ' fill="%s"' % p['ink2'])[0])
    body.append(f'<circle style="animation:rg {D}s linear -{NEG}s infinite" opacity="0" cx="{xs[-1]}" cy="{cy}" r="52" fill="none" stroke="url(#iri)" stroke-width="2.5" stroke-dasharray="{num(L)}" transform="rotate(-90 {xs[-1]} {cy})"/>')
    body.append(f'<g style="animation:trv {D}s cubic-bezier(.6,0,.4,1) -{NEG}s infinite;transform:translateX(900px)"><circle cx="{xs[0]}" cy="{cy}" r="16" fill="#5aa8ff" opacity=".22"/><circle cx="{xs[0]}" cy="{cy}" r="6" fill="#5aa8ff"/></g>')
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="You ask, it looks, it acts, you stay in control.">'
            f'<style>{"".join(css)}</style><defs>{bd_defs}{cloud_defs(4)}{F7.defs()}{F5.defs()}</defs>{"".join(body)}</svg>')


def divider(mode):
    p = PAL[mode]
    W, H = 1200, 40
    css = RM + CLOUD_CSS + '.g{animation:g 7s cubic-bezier(.45,0,.2,1) infinite}@keyframes g{0%,100%{transform:translateX(-280px)}50%{transform:translateX(280px)}}'
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="divider"><style>{css}</style>'
            f'<defs>{cloud_defs(3)}<linearGradient id="l" x1="0" x2="1"><stop offset="0" stop-color="#5aa8ff" stop-opacity="0"/><stop offset=".3" stop-color="#5aa8ff" stop-opacity=".55"/>'
            f'<stop offset=".7" stop-color="#a98bff" stop-opacity=".55"/><stop offset="1" stop-color="#ffb99a" stop-opacity="0"/></linearGradient></defs>'
            f'<rect x="60" y="19.5" width="{W-120}" height="1.2" fill="url(#l)"/>'
            f'<g class="g"><g transform="translate({W/2-10} 8)">{pointer(.85)}</g></g></svg>')


def feature_icon(name, glyph):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64" role="img" aria-label="{name}">'
            '<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#9ccbff"/><stop offset="1" stop-color="#3d8ef0"/></linearGradient>'
            '<linearGradient id="h" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".55"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient>'
            '<linearGradient id="e" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset=".6" stop-color="#cdb9ff"/><stop offset="1" stop-color="#ffc4a8"/></linearGradient></defs>'
            '<rect x="2" y="2" width="60" height="60" rx="18" fill="url(#g)"/><rect x="2.75" y="2.75" width="58.5" height="58.5" rx="17.3" fill="none" stroke="url(#e)" stroke-width="1.5"/>'
            '<rect x="6" y="5" width="52" height="24" rx="12" fill="url(#h)"/>'
            f'<g transform="translate(32 33)" fill="none" stroke="#ffffff" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">{glyph}</g></svg>')


files = {'hero-dark.svg': hero('dark'), 'hero-light.svg': hero('light'), 'demo-dark.svg': demo('dark'), 'demo-light.svg': demo('light'),
         'typing-dark.svg': typing('dark'), 'typing-light.svg': typing('light'), 'flow-dark.svg': flow('dark'), 'flow-light.svg': flow('light'),
         'divider-dark.svg': divider('dark'), 'divider-light.svg': divider('light')}
# feature icons: keep each existing glyph, re-skin the tile
for fn in sorted(os.listdir(OUT)):
    if fn.startswith('icon-'):
        src = open(os.path.join(OUT, fn)).read()
        m = re.search(r'<g transform="translate\(32 33\)"[^>]*>(.*?)</g></svg>', src, re.S)
        glyph = m.group(1) if m else ''
        if fn == 'icon-cursor.svg':
            glyph = f'<path d="{ARROW}" transform="translate(-12 -13) scale(1.05)" fill="#ffffff" stroke="none"/>'
        files[fn] = feature_icon(fn[5:-4], glyph)
for n, s in files.items():
    open(os.path.join(OUT, n), 'w').write(s)
    print('%-18s %6d B' % (n, len(s.encode())))
