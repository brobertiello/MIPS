// Render every board on the current canvas pages to PNG with headless Chrome.
// usage: node design/tools/render_all.js [outDir] [pageFilter] [nameFilter]
// Default outDir is design/screens. Needs Node 18+ and Google Chrome; the
// mockups load IBM Plex from Google Fonts, so render while online.
const fs = require('fs'), os = require('os'), path = require('path'), { execFile } = require('child_process');
const TOOLS = __dirname, D = path.join(TOOLS, '..', 'mockups');
const out = process.argv[2] || path.join(TOOLS, '..', 'screens');
const pf = process.argv[3], nf = process.argv[4];
const c = JSON.parse(fs.readFileSync(path.join(D, 'canvas.json'), 'utf8'));
// Pages run/lab/explore hold the early explorations; their sources are not in this folder.
const PAGES = ['wb', 'system', 'states', 'more', 'windows'];
const CHROME = process.env.CHROME || (process.platform === 'win32'
  ? 'C:/Program Files/Google/Chrome/Application/chrome.exe'
  : process.platform === 'darwin' ? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' : 'google-chrome');

const jobs = [];
for (const [f, b] of Object.entries(c.boards)) {
  if (!PAGES.includes(b.page) || (pf && b.page !== pf)) continue;
  const name = f.replace('.dc.html', '');
  if (nf && !name.includes(nf)) continue;
  const p = path.join(D, f);
  if (!fs.existsSync(p)) { console.log('MISSING', f); continue; }
  const body = fs.readFileSync(p, 'utf8').split('<x-dc>')[1].split('</x-dc>')[0].replace(/<helmet>[\s\S]*?<\/helmet>/, '').trim();
  // A wrapper board mounts one core component with attributes; anything else renders as itself.
  let comp = name, attrs = '';
  const m = body.match(/^<dc-import\s+name="(\w+)"([^>]*)><\/dc-import>$/);
  if (m) {
    comp = m[1];
    attrs = [...m[2].matchAll(/([\w-]+)="([^"]*)"/g)].filter(a => a[1] !== 'hint-size').map(a => a[1] + '=' + a[2]).join(' ');
  }
  jobs.push({ name, page: b.page, w: b.w, h: b.h, comp, attrs, title: b.title });
}

fs.mkdirSync(out, { recursive: true });
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'mips-design-'));
const run = (cmd, args) => new Promise((res, rej) => execFile(cmd, args, { maxBuffer: 1e8 }, (e, so, se) => e ? rej(new Error(se || e.message)) : res(so)));
let next = 0;
const fails = [];
async function worker(k) {
  while (next < jobs.length) {
    const j = jobs[next++];
    const dir = path.join(out, (PAGES.indexOf(j.page) + 1) + '-' + j.page);
    fs.mkdirSync(dir, { recursive: true });
    const html = path.join(tmp, j.name + '.html'), png = path.join(dir, j.name + '.png');
    try {
      await run(process.execPath, [path.join(TOOLS, 'rt_render.js'), D, j.comp, j.attrs, html]);
      await run(CHROME, ['--headless=new', '--disable-gpu', '--hide-scrollbars', '--user-data-dir=' + path.join(tmp, 'chrome' + k),
        '--virtual-time-budget=5000', `--window-size=${j.w},${j.h}`, '--screenshot=' + png, 'file:///' + html.split(path.sep).join('/')]);
      if (!fs.existsSync(png)) throw new Error('no png written');
    } catch (e) { fails.push(j.name + ': ' + e.message.slice(0, 200)); }
  }
}
(async () => {
  await Promise.all([...Array(6)].map((_, k) => worker(k)));
  if (!pf && !nf) {
    const index = jobs.map(j => ({ name: j.name, page: j.page, title: j.title, component: j.comp, attrs: j.attrs, w: j.w, h: j.h }));
    fs.writeFileSync(path.join(out, 'index.json'), JSON.stringify(index, null, 1) + '\n');
  }
  fs.rmSync(tmp, { recursive: true, force: true });
  console.log('rendered', jobs.length - fails.length, '/', jobs.length);
  fails.forEach(f => console.log('FAIL', f));
  process.exitCode = fails.length ? 1 : 0;
})();
