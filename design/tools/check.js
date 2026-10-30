const fs = require('fs'), path = require('path');
const dir = process.argv[2];
const files = fs.readdirSync(dir).filter(f => f.endsWith('.dc.html')).sort();
const decode = s => s.replace(/&#39;/g, "'").replace(/&apos;/g, "'").replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&#(\d+);/g, (_, n) => String.fromCharCode(+n)).replace(/&amp;/g, '&');
const PRE = "class DCLogic { constructor(p){ this.props = p || {}; } setState(){} }\n";
const failures = [], warnings = [], info = {};
const comps = {};
for (const f of files) {
  const src = fs.readFileSync(path.join(dir, f), 'utf8');
  const name = f.replace(/\.dc\.html$/, '');
  const c = { f, name, src };
  comps[name] = c;
  const m = src.match(/<script\b[^>]*\bdata-dc-script\b[^>]*>([\s\S]*?)<\/script>/);
  if (!m) { failures.push({ file: f, state: '-', hole: '-', msg: 'no data-dc-script' }); continue; }
  const tag = m[0].slice(0, m[0].indexOf('>') + 1);
  c.code = m[1];
  const pm = tag.match(/data-props='([^']*)'/) || tag.match(/data-props="([^"]*)"/);
  c.props = {};
  if (!pm) failures.push({ file: f, state: '-', hole: '-', msg: 'no data-props' });
  else {
    try { c.props = JSON.parse(decode(pm[1])); }
    catch (e) { failures.push({ file: f, state: '-', hole: '-', msg: 'data-props JSON parse error: ' + e.message }); }
    for (const [k, v] of Object.entries(c.props)) {
      if (k === '$preview') { if (!v || typeof v !== 'object' || Object.values(v).some(x => typeof x === 'object')) failures.push({ file: f, state: '-', hole: '-', msg: '$preview not flat' }); continue; }
      if (k.startsWith('$')) { warnings.push(`${f}: unknown special key ${k}`); continue; }
      if (!v || typeof v !== 'object' || Array.isArray(v) || typeof v.editor !== 'string') { failures.push({ file: f, state: '-', hole: '-', msg: `prop ${k} is not a top-level {editor,...} prop` }); continue; }
      const extra = Object.keys(v).filter(x => !['editor', 'options', 'default', 'label', 'description', 'min', 'max', 'step'].includes(x));
      if (extra.length) failures.push({ file: f, state: '-', hole: '-', msg: `prop ${k} has non-top-level keys: ${extra.join(',')}` });
      for (const [kk, vv] of Object.entries(v)) if (kk !== 'options' && vv && typeof vv === 'object') failures.push({ file: f, state: '-', hole: '-', msg: `prop ${k}.${kk} is nested object` });
      if (v.editor === 'enum') {
        if (!Array.isArray(v.options) || !v.options.length || v.options.some(o => typeof o !== 'string')) failures.push({ file: f, state: '-', hole: '-', msg: `enum prop ${k} has bad options` });
        else if (!v.options.includes(v.default)) failures.push({ file: f, state: '-', hole: '-', msg: `enum prop ${k} default "${v.default}" not in options` });
        const dup = (v.options || []).filter((o, i) => v.options.indexOf(o) !== i); if (dup.length) failures.push({ file: f, state: '-', hole: '-', msg: `enum prop ${k} duplicate options ${dup}` });
      }
    }
  }
  const xm = src.match(/<x-dc>([\s\S]*?)<\/x-dc>/);
  c.tpl = xm ? xm[1] : '';
  if (!xm) failures.push({ file: f, state: '-', hole: '-', msg: 'no <x-dc> template' });
}
function analyze(tpl) {
  const t = tpl.replace(/<!--[\s\S]*?-->/g, '');
  const re = /<sc-for\b([^>]*)>|<\/sc-for>|\{\{\s*([^}]*?)\s*\}\}/g;
  const stack = []; const holes = []; const loops = []; let m; let unbalanced = false;
  while ((m = re.exec(t))) {
    if (m[0].startsWith('<sc-for')) {
      const list = (m[1].match(/\blist="\{\{\s*([^}]*?)\s*\}\}"/) || [])[1];
      const as = (m[1].match(/\bas="([^"]*)"/) || [])[1];
      const scope = stack.slice();
      if (list) holes.push({ path: list, scope, isList: true });
      loops.push({ list, as, scope });
      stack.push(as);
    } else if (m[0] === '</sc-for>') { if (!stack.length) unbalanced = true; stack.pop(); }
    else holes.push({ path: m[2], scope: stack.slice() });
  }
  if (stack.length) unbalanced = true;
  return { holes, loops, unbalanced };
}
function resolve(obj, p) { let v = obj; for (const s of p.split('.')) { if (v == null) return undefined; v = v[s]; } return v; }
function product(lists) { return lists.reduce((acc, [k, opts]) => acc.flatMap(a => opts.map(o => Object.assign({}, a, { [k]: o }))), [{}]); }
let compCount = 0, stateCount = 0, extraStateCount = 0; const skipped = [];
for (const c of Object.values(comps)) {
  if (!c.code) continue;
  let Component;
  try { Component = new Function(PRE + c.code + '\n;return Component;')(); }
  catch (e) { failures.push({ file: c.f, state: '-', hole: '-', msg: 'script eval error: ' + e.message }); continue; }
  const defaults = {}; const enums = [];
  for (const [k, v] of Object.entries(c.props)) { if (k.startsWith('$') || !v || typeof v !== 'object') continue; defaults[k] = v.default; if (v.editor === 'enum' && Array.isArray(v.options)) enums.push([k, v.options]); }
  let base;
  try { base = new Component(Object.assign({}, defaults)).renderVals(); } catch (e) { base = null; }
  const { holes, loops, unbalanced } = analyze(c.tpl);
  if (unbalanced) failures.push({ file: c.f, state: '-', hole: '-', msg: 'unbalanced sc-for' });
  if (base && typeof base === 'object' && Object.keys(base).length === 0) {
    const real = holes.filter(h => !h.scope.includes(h.path.split('.')[0]) && !/^(true|false)$/.test(h.path));
    skipped.push(c.f);
    if (real.length) failures.push({ file: c.f, state: 'default', hole: real.map(h => h.path).join(','), msg: 'wrapper returns {} but template has holes' });
    continue;
  }
  compCount++;
  let combos = product(enums);
  if (combos.length > 5000) { warnings.push(`${c.f}: ${combos.length} combos, using one-at-a-time`); combos = [{}]; for (const [k, o] of enums) for (const x of o) combos.push({ [k]: x }); }
  info[c.f] = { enums: enums.map(([k, o]) => `${k}(${o.length})`).join(' x ') || '(none)', combos: combos.length, extra: 0 };
  const listWarn = new Set();
  const checkResult = (label, r) => {
    if (!r || typeof r !== 'object') { failures.push({ file: c.f, state: label, hole: '-', msg: 'renderVals returned non-object' }); return; }
    for (const h of holes) {
      const first = h.path.split('.')[0];
      if (/^(true|false)$/.test(h.path)) continue;
      if (h.scope.includes(first)) continue;
      if (!(first in r)) failures.push({ file: c.f, state: label, hole: h.path, msg: 'first segment missing from renderVals result' });
    }
    // secondary: loop list values should be arrays; loop item fields used should exist
    for (const L of loops) {
      if (!L.list) continue;
      const lf = L.list.split('.')[0];
      if (L.scope.includes(lf)) continue;
      const v = resolve(r, L.list);
      if (v !== undefined && !Array.isArray(v)) listWarn.add(`${c.f}: sc-for list {{${L.list}}} is ${typeof v}, not array [${label}]`);
    }
  };
  const runOne = (label, props, statePatch) => {
    let inst, r;
    try {
      inst = new Component(props);
      if (statePatch) inst.state = Object.assign({}, inst.state, statePatch);
      r = inst.renderVals();
    } catch (e) { failures.push({ file: c.f, state: label, hole: '-', msg: 'renderVals threw: ' + e.message }); return null; }
    checkResult(label, r);
    return r;
  };
  for (const combo of combos) {
    const label = Object.entries(combo).map(([k, v]) => `${k}=${v}`).join(',') || 'default';
    const props = Object.assign({}, defaults, combo);
    const out = runOne(label, props);
    stateCount++;
    if (!out) continue;
    // interactive internal states: capture setState patches from handlers in result, re-render with each
    const patches = [];
    const rec = new Component(props);
    rec.setState = (p) => { patches.push(typeof p === 'function' ? p(rec.state, rec.props) : p); };
    let r2; try { r2 = rec.renderVals(); } catch (e) { continue; }
    const fns = []; const walk = (v, d) => { if (d > 5 || v == null) return; if (typeof v === 'function') fns.push(v); else if (Array.isArray(v)) v.forEach(x => walk(x, d + 1)); else if (typeof v === 'object') Object.values(v).forEach(x => walk(x, d + 1)); };
    walk(r2, 0);
    for (const fn of fns) { try { fn({ target: { value: '' }, currentTarget: { value: '' }, preventDefault() {}, stopPropagation() {} }); } catch (e) {} }
    const uniq = [...new Map(patches.filter(p => p && typeof p === 'object').map(p => [JSON.stringify(p), p])).values()];
    for (const p of uniq) { runOne(label + ' +setState' + JSON.stringify(p), props, p); extraStateCount++; info[c.f].extra++; }
  }
  for (const w of listWarn) warnings.push(w);
}
let importCount = 0;
for (const c of Object.values(comps)) {
  const t = c.src.replace(/<!--[\s\S]*?-->/g, '');
  for (const m of t.matchAll(/<dc-import\b([^>]*)>/g)) {
    importCount++;
    const attrs = {}; for (const a of m[1].matchAll(/([a-zA-Z-]+)="([^"]*)"/g)) attrs[a[1]] = a[2];
    const X = attrs.name; const tgt = comps[X];
    if (!X || !tgt) { failures.push({ file: c.f, state: 'dc-import', hole: `name="${X}"`, msg: `no ${X}.dc.html` }); continue; }
    for (const k of ['state', 'tab', 'kind']) {
      if (!(k in attrs)) continue;
      const v = attrs[k]; const pd = tgt.props && tgt.props[k];
      if (/\{\{/.test(v)) { warnings.push(`${c.f}: dc-import ${X} ${k}="${v}" is dynamic`); continue; }
      if (!pd) failures.push({ file: c.f, state: 'dc-import', hole: `${X} ${k}="${v}"`, msg: `${X} declares no "${k}" prop` });
      else if (pd.editor === 'enum' && !(pd.options || []).includes(v)) failures.push({ file: c.f, state: 'dc-import', hole: `${X} ${k}="${v}"`, msg: `"${v}" not in ${X}.${k} options` });
    }
    for (const k of Object.keys(attrs)) {
      if (['name', 'state', 'tab', 'kind'].includes(k) || k.startsWith('hint-')) continue;
      const pd = tgt.props && tgt.props[k];
      if (!pd) warnings.push(`${c.f}: dc-import ${X} passes undeclared attr ${k}="${attrs[k]}"`);
      else if (pd.editor === 'enum' && !(pd.options || []).includes(attrs[k])) failures.push({ file: c.f, state: 'dc-import', hole: `${X} ${k}="${attrs[k]}"`, msg: 'not in options' });
    }
  }
}
const agg = new Map();
for (const f of failures) { const k = f.file + '|' + f.hole + '|' + f.msg; if (!agg.has(k)) agg.set(k, Object.assign({}, f, { states: [] })); agg.get(k).states.push(f.state); }
console.log(JSON.stringify({ files: files.length, componentsChecked: compCount, wrappersSkipped: skipped.length, skipped, propStatesChecked: stateCount, interactiveStatesChecked: extraStateCount, dcImportsChecked: importCount, rawFailureCount: failures.length, failures: [...agg.values()].map(x => Object.assign(x, { states: x.states.length > 8 ? x.states.slice(0, 8).concat(['...+' + (x.states.length - 8)]) : x.states })), warnings, info }, null, 1));
