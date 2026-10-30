// Render a .dc.html component (with nested dc-import) to static HTML for screenshots.
// usage: node rt_render.js projectDir Component 'state=x tab=y' out.html
const fs = require('fs'), path = require('path');
const [dir, name, attrStr, out] = process.argv.slice(2);
const DC = 'class DCLogic { constructor(p){ this.props = p || {}; } setState(o){ this.state = Object.assign({}, this.state, o); } }\n';
const cache = {};
function load(n) {
  if (cache[n]) return cache[n];
  const src = fs.readFileSync(path.join(dir, n + '.dc.html'), 'utf8');
  const m = src.match(/<script type="text\/x-dc" data-dc-script data-props='([^']*)'>([\s\S]*?)<\/script>/);
  const Component = new Function(DC + m[2] + '\nreturn Component;')();
  const body = src.split('<x-dc>')[1].split('</x-dc>')[0];
  const helmet = (body.match(/<helmet>([\s\S]*?)<\/helmet>/) || [, ''])[1];
  const tpl = body.replace(/<helmet>[\s\S]*?<\/helmet>/, '');
  return (cache[n] = { Component, helmet, tree: parse(tpl), props: JSON.parse(m[1]) });
}
function parse(s) {
  const re = /<sc-for\s+([^>]*)>|<\/sc-for>|<sc-if\s+([^>]*)>|<\/sc-if>/g;
  const root = { kids: [] }; const stack = [root]; let last = 0, mm;
  while ((mm = re.exec(s))) {
    if (mm.index > last) stack[stack.length - 1].kids.push(s.slice(last, mm.index));
    last = re.lastIndex;
    const t = mm[0];
    if (t.startsWith('<sc-for')) { const n = { type: 'for', attrs: mm[1], kids: [] }; stack[stack.length - 1].kids.push(n); stack.push(n); }
    else if (t.startsWith('<sc-if')) { const n = { type: 'if', attrs: mm[2], kids: [] }; stack[stack.length - 1].kids.push(n); stack.push(n); }
    else stack.pop();
  }
  root.kids.push(s.slice(last)); return root;
}
const attr = (a, k) => { const r = a.match(new RegExp(k + '="([^"]*)"')); return r ? r[1] : null; };
function look(e, scope) {
  e = e.trim(); if (e === 'true') return true; if (e === 'false') return false;
  let v = scope; for (const g of e.split('.')) { if (v == null) { console.error('unresolved', e); return ''; } v = v[g]; }
  return v;
}
const esc = (v) => String(v).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
function fill(text, scope) {
  text = text.replace(/\{\{([^}]*)\}\}/g, (_, e) => { const v = look(e, scope); return typeof v === 'function' || v == null ? '' : esc(v); });
  return text.replace(/<dc-import\s+([^>]*)><\/dc-import>/g, (_, a) => {
    const props = {}; for (const mm of a.matchAll(/([\w-]+)="([^"]*)"/g)) if (mm[1] !== 'name' && mm[1] !== 'hint-size') props[mm[1]] = mm[2];
    return '<div style="flex-shrink:0">' + render(attr(a, 'name'), props) + '</div>';
  });
}
function ev(node, scope) {
  let o = '';
  for (const k of node.kids) {
    if (typeof k === 'string') { o += fill(k, scope); continue; }
    if (k.type === 'if') { if (look(attr(k.attrs, 'value').replace(/[{}]/g, ''), scope)) o += ev(k, scope); }
    else { const list = look(attr(k.attrs, 'list').replace(/[{}]/g, ''), scope) || []; const as = attr(k.attrs, 'as'); list.forEach((it) => { o += ev(k, Object.assign(Object.create(scope), { [as]: it })); }); }
  }
  return o;
}
function render(n, props) { const c = load(n); const inst = new c.Component(props); return ev(c.tree, inst.renderVals()); }
const props = {}; for (const mm of (attrStr || '').matchAll(/(\w+)=(\S+)/g)) props[mm[1]] = mm[2];
const html = render(name, props);
fs.writeFileSync(out, '<!doctype html><html><head><meta charset="utf-8">' + load(name).helmet + '<style>sc-for,sc-if{display:contents}</style></head><body>' + html + '</body></html>');
console.log('wrote', out);
