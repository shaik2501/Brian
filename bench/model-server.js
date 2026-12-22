// A pretend Gemini for practice-page tests. Usage: node model-server.js <script.json> <port> <log.txt>
// Plays the script's steps in order, one per model request. A call may name its control instead of giving a number:
//   {"name":"click_element","find":{"type":"Button","name":"Archive later"}}   -> args.id looked up in the request's element list
//   {"name":"click","at":{"type":"Button","name":"Archive later"},"target":"..."}  -> x,y taken from that control's position
//   {"name":"click","x":222,"y":315,"target":"Archive later button"}               -> plain coordinates
// It logs the element list and every PROBLEM / rejected line the request carried. Listens on 127.0.0.1 only.
const http = require('http'), fs = require('fs');
const [script, port, logf] = process.argv.slice(2);
const steps = JSON.parse(fs.readFileSync(script, 'utf8')).steps;
let n = 0;
const log = (s) => fs.appendFileSync(logf, s + '\n');
log('--- server start, ' + steps.length + ' scripted steps');
function lastUserText(body) {
  const cs = body.contents || [];
  for (let i = cs.length - 1; i >= 0; i--) {
    if (cs[i].role === 'user') {
      const t = (cs[i].parts || []).map(p => p.text || '').join('\n');
      if (/\[\d+\] /.test(t)) return t;
    }
  }
  return cs.map(c => (c.parts || []).map(p => p.text || '').join('\n')).join('\n');
}
function parseList(t) {
  const out = [], re = /^\[(\d+)\] (?:\[dialog\] )?(\w+) "(.*)" @(-?\d+),(-?\d+)/gm;
  let m;
  while ((m = re.exec(t))) out.push({ id: +m[1], type: m[2], name: m[3], x: +m[4], y: +m[5] });
  return out;
}
function look(list, f) {
  const hit = list.filter(e => (!f.type || e.type.toLowerCase() === f.type.toLowerCase()) && (f.exact ? e.name === f.name : e.name.toLowerCase() === String(f.name).toLowerCase()));
  return hit[0] || list.find(e => e.name.toLowerCase().includes(String(f.name).toLowerCase()));
}
function resolve(call, list) {
  const a = Object.assign({}, call.args || {});
  for (const k of ['x', 'y', 'button', 'count', 'target', 'text', 'replace', 'summary', 'keys', 'question', 'title_contains', 'name', 'ms','choices']) if (call[k] !== undefined && k !== 'name') a[k] = call[k];
  if (call.find) { const e = look(list, call.find); if (!e) { log('  !! control not in the list: ' + JSON.stringify(call.find)); a.id = 9999; } else a.id = e.id; }
  if (call.at) { const e = look(list, call.at); if (e) { a.x = e.x; a.y = e.y; } else log('  !! control not in the list: ' + JSON.stringify(call.at)); }
  return { name: call.name, args: a };
}
http.createServer((req, res) => {
  let data = '';
  req.on('data', c => data += c);
  req.on('end', () => {
    if (req.method === 'GET') { res.writeHead(200, { 'content-type': 'application/json' }); return res.end('{"models":[]}'); }
    let body = {}; try { body = JSON.parse(data); } catch (e) {}
    const text = lastUserText(body), list = parseList(text);
    n++;
    log('=== request ' + n + ' (' + req.url.split('?')[0].split('/').pop() + ') elements:');
    for (const e of list) log('   [' + e.id + '] ' + e.type + ' "' + e.name + '" @' + e.x + ',' + e.y);
    for (const l of text.split('\n')) if (/PROBLEM|rejected|not pressed|not typed|NOT pressed|Brian saw no change|no effect/i.test(l)) log('   >> ' + l.slice(0, 300));
    const st = steps[n - 1] || { calls: [{ name: 'done', summary: 'script ended' }] };
    const calls = st.calls.map(c => resolve(c, list));
    log('  -> ' + calls.map(c => c.name + ' ' + JSON.stringify(c.args)).join(' | '));
    const parts = calls.map(c => ({ functionCall: { name: c.name, args: c.args } }));
    const reply = { candidates: [{ content: { role: 'model', parts }, finishReason: 'STOP' }], usageMetadata: { promptTokenCount: 1, candidatesTokenCount: 1, totalTokenCount: 2 } };
    if (/stream/i.test(req.url)) {
      res.writeHead(200, { 'content-type': 'text/event-stream' });
      res.end('data: ' + JSON.stringify(reply) + '\n\n');
    } else {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(reply));
    }
  });
}).listen(+port, '127.0.0.1', () => log('listening on ' + port));
