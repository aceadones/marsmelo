#!/usr/bin/env python3
"""Renders the README pop-out compositions (scripts/readme/html/*.html) to transparent 2x PNGs in assets/readme/.

Needs: Brave or Chrome (headless), Pillow. Optional: the `imagequant` Python package (libimagequant) to shrink the PNGs.
    python3 -m venv .venv && .venv/bin/pip install Pillow imagequant
    .venv/bin/python scripts/readme/render.py            # all
    .venv/bin/python scripts/readme/render.py hero demo  # some
"""
import os, subprocess, sys, tempfile
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, '..', '..', 'assets', 'readme'))
BROWSERS = ['/Applications/Brave Browser.app/Contents/MacOS/Brave Browser',
            '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', 'chromium', 'google-chrome']
# name: (css width, css height). Rendered at 2x.
SCENES = {'hero': (900, 550), 'flow': (900, 360), 'demo': (900, 536), 'phone': (900, 560)}


def browser():
    for b in BROWSERS:
        if os.path.exists(b) or subprocess.run(['which', b], capture_output=True).returncode == 0:
            return b
    sys.exit('no Brave/Chrome found')


def shrink(src, dst):
    im = Image.open(src).convert('RGBA')
    try:
        import imagequant
        q = imagequant.quantize_pil_image(im, dithering_level=0.9, max_colors=256, min_quality=70, max_quality=95)
        q.save(dst, optimize=True)
    except ImportError:
        im.save(dst, optimize=True)


def main(names):
    b = browser()
    for n in names:
        w, h = SCENES[n]
        with tempfile.TemporaryDirectory() as td:
            raw = os.path.join(td, 'raw.png')
            subprocess.run([b, '--headless', '--hide-scrollbars', '--default-background-color=00000000',
                            '--force-device-scale-factor=2', '--screenshot=' + raw, '--window-size=%d,%d' % (w, h),
                            '--virtual-time-budget=4000', 'file://' + os.path.join(HERE, 'html', n + '.html')],
                           check=True, capture_output=True)
            dst = os.path.join(OUT, n + '.png')
            shrink(raw, dst)
            print('%-10s %dx%d  %4d KB (raw %d KB)' % (n + '.png', w * 2, h * 2, os.path.getsize(dst) // 1024, os.path.getsize(raw) // 1024))


if __name__ == '__main__':
    main(sys.argv[1:] or list(SCENES))
