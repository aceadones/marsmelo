// MarsMelo README art helpers. The cursor is a tailless, soft-cornered arrowhead (tip up-left),
// built as a real 3D stack: a white face with a dark outline over an extruded charcoal body.
const ARROW = 'M3.4 1.7L23.2 9.5Q25.3 10.4 23.2 11.3L14.8 14.8L11.3 23.2Q10.4 25.3 9.5 23.2L1.7 3.4Q1 1 3.4 1.7Z';
let _uid = 0;

function svgArrow(size, inner) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 26 26" style="position:absolute;left:0;top:0;overflow:visible">${inner}</svg>`;
}

// el: an absolutely positioned element (gets transform-style:preserve-3d).
// opts.theme 'light' = white face, dark outline (for dark stages); 'dark' = near-black face, light rim.
function cursor(el, { size = 120, depth = 12, step = 0.9, glow = true, theme = 'light' } = {}) {
  const id = 'c' + (++_uid);
  el.style.width = el.style.height = size + 'px';
  el.style.transformStyle = 'preserve-3d';
  let h = '';
  if (glow) {
    h += `<div style="position:absolute;left:${-size * .12}px;top:${-size * .12}px;width:${size * 1.15}px;height:${size * 1.15}px;border-radius:50%;
      background:radial-gradient(closest-side,rgba(255,255,255,.6),rgba(255,255,255,.22) 50%,rgba(255,255,255,0) 100%);filter:blur(${size * .06}px);transform:translateZ(${-depth * step - 6}px)"></div>`;
  }
  const side = theme === 'light' ? ['#8F8D88', '#3F3E3B'] : ['#4A4946', '#1A1A19'];
  for (let i = depth; i >= 1; i--) {
    const t = i / depth;
    const c = mix(side[0], side[1], t);
    h += `<div style="position:absolute;inset:0;transform:translateZ(${-i * step}px)">${svgArrow(size, `<path d="${ARROW}" fill="${c}" stroke="${c}" stroke-width="1.3" stroke-linejoin="round"/>`)}</div>`;
  }
  const face = theme === 'light'
    ? `<defs><linearGradient id="${id}f" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#FFFFFF"/><stop offset="1" stop-color="#E9E7E1"/></linearGradient></defs>
       <path d="${ARROW}" fill="url(#${id}f)" stroke="#0E0E0D" stroke-width=".85" stroke-linejoin="round"/>
       <path d="M4.2 3.2L21 9.9" stroke="#fff" stroke-width=".7" stroke-linecap="round" opacity=".9"/>`
    : `<defs><linearGradient id="${id}f" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#3A3936"/><stop offset="1" stop-color="#0E0E0D"/></linearGradient></defs>
       <path d="${ARROW}" fill="url(#${id}f)" stroke="#F2F0EA" stroke-width="1.1" stroke-linejoin="round"/>`;
  h += `<div style="position:absolute;inset:0;transform:translateZ(0)">${svgArrow(size, face)}</div>`;
  el.innerHTML = h;
}

// soft cast shadow of the cursor on a surface: position it yourself
function cursorShadow(el, { size = 120, blur = 8, opacity = .38 } = {}) {
  el.style.width = el.style.height = size + 'px';
  el.innerHTML = svgArrow(size, `<path d="${ARROW}" fill="#000"/>`);
  el.style.filter = `blur(${blur}px)`;
  el.style.opacity = opacity;
}

function flatArrow(size, fill = '#fff', stroke = 'none', sw = 0) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 26 26"><path d="${ARROW}" fill="${fill}" stroke="${stroke}" stroke-width="${sw}" stroke-linejoin="round"/></svg>`;
}

function mix(a, b, t) {
  const p = s => [1, 3, 5].map(i => parseInt(s.slice(i, i + 2), 16));
  const A = p(a), B = p(b);
  return '#' + A.map((v, i) => Math.round(v + (B[i] - v) * t).toString(16).padStart(2, '0')).join('');
}

function ring(n, frac = .62) {
  const r = 14, L = 2 * Math.PI * r;
  return `<div class="ring"><svg viewBox="0 0 34 34"><circle cx="17" cy="17" r="${r}" fill="none" stroke="#E4E2DC" stroke-width="3"/>
    <circle cx="17" cy="17" r="${r}" fill="none" stroke="#0E0E0D" stroke-width="3" stroke-linecap="round" stroke-dasharray="${L * frac} ${L}" transform="rotate(-90 17 17)"/></svg><b>${n}</b></div>`;
}

document.addEventListener('DOMContentLoaded', () => {
  document.querySelectorAll('[data-cursor]').forEach(el => cursor(el, JSON.parse(el.dataset.cursor || '{}')));
  document.querySelectorAll('[data-cshadow]').forEach(el => cursorShadow(el, JSON.parse(el.dataset.cshadow || '{}')));
  document.querySelectorAll('[data-ring]').forEach(el => { el.outerHTML = ring(el.dataset.ring, +(el.dataset.frac || .62)); });
  document.querySelectorAll('[data-arrow]').forEach(el => { const o = JSON.parse(el.dataset.arrow); el.innerHTML = flatArrow(o.size, o.fill, o.stroke, o.sw); });
});
