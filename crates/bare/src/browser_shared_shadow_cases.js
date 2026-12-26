// Cases for shared shadow rules. The same code runs in Bare (browser_shared_shadow_tests.rs) and in Chrome (the expected values).
// Each case has the CSS of the page and a function that builds trees and gives the computed values, joined by ",".
function mk(tag, sheets, html, light) {
  const h = document.createElement(tag);
  document.body.appendChild(h);
  const r = h.attachShadow({ mode: 'open' });
  r.innerHTML = sheets.map(s => '<style>' + s + '</style>').join('') + html;
  if (light) h.innerHTML = light;
  return [h, r];
}
const col = (el, p) => getComputedStyle(el).getPropertyValue(p || 'color');
const CASES = {
  // `:host` against rules of the page, and the same list in two trees.
  host: {
    css: 'x-a { color: red } x-b { color: red !important } x-c { color: red }',
    run() {
      const out = [];
      for (let i = 0; i < 2; i++) {
        const [a] = mk('x-a', [':host { color: blue }'], '<p></p>');
        const [b] = mk('x-b', [':host { color: blue !important }'], '<p></p>');
        const [c] = mk('x-c', [':host(.k) { color: blue }'], '<p></p>');
        c.className = 'k';
        out.push(col(a), col(b), col(c));
      }
      return out.join();
    },
  },
  // `::slotted()` against rules of the page.
  slotted: {
    css: 'span { color: red } i { color: red }',
    run() {
      const out = [];
      for (let i = 0; i < 2; i++) {
        const [h] = mk('x-a', ['::slotted(span), ::slotted(b) { color: blue } ::slotted(i) { color: blue !important }'], '<slot></slot>', '<span></span><i></i><b></b>');
        out.push(...[...h.children].map(c => col(c)));
      }
      return out.join();
    },
  },
  // `::part()` through nested trees. The outer trees share their rules.
  part: {
    css: 'x-o::part(x) { color: red }',
    run() {
      const out = [];
      for (let i = 0; i < 3; i++) {
        const [o, ro] = mk('x-o', ['x-i::part(x) { color: green } x-i::part(y) { color: green !important } x-i::part(z) { color: green }'], '<x-i></x-i>');
        const xi = ro.querySelector('x-i');
        xi.setAttribute('exportparts', 'x');
        const ri = xi.attachShadow({ mode: 'open' });
        ri.innerHTML = '<style>p { color: blue }</style><p part="x"></p><p part="y"></p><p part="z" style="color: black"></p>';
        out.push(...[...ri.querySelectorAll('p')].map(p => col(p)));
        o.className = 'k';
      }
      return out.join();
    },
  },
  // `!important` and `revert-layer` in shadow sheets, in trees with the same list.
  layers: {
    css: 'p { color: red }',
    run() {
      const out = [];
      for (let i = 0; i < 2; i++) {
        const [, r] = mk('x-a', ['@layer a { p { color: red; width: 10px !important } } @layer b { p { color: revert-layer; width: 20px !important; height: revert-layer } } p.u { color: blue }'], '<p></p><p class="u"></p>');
        out.push(...[...r.querySelectorAll('p')].flatMap(p => [col(p), col(p, 'width'), col(p, 'height')]));
      }
      return out.join();
    },
  },
  // Sibling trees with opposite layer order, then two trees that share the list.
  order: {
    css: '',
    run() {
      const out = [];
      const a = '@layer a { p { color: red } } @layer b { p { color: blue } }';
      for (const s of ['@layer a, b; ' + a, '@layer b, a; ' + a, '@layer a, b; ' + a, '@layer b, a; ' + a]) {
        const [, r] = mk('x-a', [s], '<p></p>');
        out.push(col(r.querySelector('p')));
      }
      return out.join();
    },
  },
  // Lists A-B-A, A-B, B-A. Trees that share a list or only its first sheet.
  lists: {
    css: '',
    run() {
      const out = [];
      const A = 'p { color: red }', B = 'p { color: blue }', C = 'p { background-color: blue }';
      for (const l of [[A, B, A], [A, B], [B, A], [A, B, A], [A, C], [A], [A, B]]) {
        const [, r] = mk('x-a', l, '<p></p>');
        out.push(col(r.querySelector('p')) + '/' + col(r.querySelector('p'), 'background-color'));
      }
      return out.join();
    },
  },
  // `@property` in a shadow sheet.
  property: {
    css: '',
    run() {
      const out = [];
      for (let i = 0; i < 2; i++) {
        const [, r] = mk('x-a', ['@property --w { syntax: "<length>"; inherits: false; initial-value: 5px } p { width: var(--w, 9px) }'], '<p></p>');
        out.push(col(r.querySelector('p'), 'width'), col(r.querySelector('p'), '--w'));
      }
      return out.join();
    },
  },
};
