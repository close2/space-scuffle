'use strict';
// node bars.js <reference sum output> <arm sum output>: plan Amendment 6 (a)'s bars for one seed set (`node run.js sum dev`
// or `sum held <seed>` outputs), the arm judged against the reference column. Prints one line per family and PASS/FAIL.
const fs = require('fs');
const parse = (f) => { const out = {};
  for (const l of fs.readFileSync(f, 'utf8').split('\n')) { const m = /^(\w+)\s+cases=/.exec(l); if (!m) continue; const d = {};
    for (const [, k, v] of l.matchAll(/(\w+(?:\/1k)?)=(\S+)/g)) d[k] = v; out[m[1]] = d; }
  return out; };
const [ref, arm] = process.argv.slice(2).map(parse), num = (x) => +x, list = (x) => (x || '').split(',').filter(Boolean);
const sum = (a) => a.reduce((s, x) => s + x, 0), att = (x) => sum(list(x).map(v => +v.split('/')[0]));
let ok = true; const line = (fam, checks) => { const bad = checks.filter(c => !c[1]); if (bad.length) ok = false; console.log(fam.padEnd(9), bad.length ? 'FAIL ' + bad.map(c => c[0]).join('; ') : 'pass', '|', checks.map(c => c[0]).join('; ')); };
for (const [fam, a] of Object.entries(arm)) { const r = ref[fam] || {};
  const c = [[`pushedOut ${a.pushedOut}`, num(a.pushedOut) === 0], [`holdMoved ${a.holdMoved}`, num(a.holdMoved) === 0]];
  const inc = num(a.incomplete), rv = num(a['rev/1k']), wm = num(a.revMax);
  if (fam === 'blocked') c.push([`rev ${rv}`, rv === 0], [`flips ${a['flips/1k']}`, num(a['flips/1k']) === 0], [`detour ${a.worstDetour} <= 1.20`, num(a.worstDetour) <= 1.2], [`friendsDisplaced ${a.friendsDisplaced} <= 0.05`, num(a.friendsDisplaced) <= 0.05]);
  if (fam === 'unreach') c.push([`rev ${rv}`, rv === 0], [`incomplete ${inc}`, inc === 0]);
  if (fam === 'choke') { const fa = list(a.flow).map(Number), fr = list(r.flow).map(Number), worst = Math.min(...fa.map((f, i) => f / fr[i]));
    c.push([`incomplete ${inc}`, inc === 0], [`rev/1k ${rv} <= 1.0`, rv <= 1.0], [`worst ${wm} <= 5`, wm <= 5], [`flow min ratio ${worst.toFixed(3)} >= 0.85`, fa.length === fr.length && worst >= 0.85], [`maxOv ${a.maxOv} <= 0.45`, num(a.maxOv) <= 0.45]); }
  if (fam === 'surround') { const aa = att(a.att), ar = att(r.att), fa = sum(list(a.fillSecs).map(Number)), fr = sum(list(r.fillSecs).map(Number));
    c.push([`incomplete ${inc} <= 1`, inc <= 1], [`rev/1k ${rv} <= 6`, rv <= 6], [`att ${aa}/${ar} >= 0.95`, aa >= 0.95 * ar], [`fill ${fa.toFixed(1)}/${fr.toFixed(1)} <= 1.15`, fa <= 1.15 * fr + 1e-9], [`enemyOv ${a.enemyOv} <= 0.10`, num(a.enemyOv) <= 0.1], [`maxOv ${a.maxOv} <= 0.50`, num(a.maxOv) <= 0.5]); }
  if (fam === 'firing') c.push([`incomplete ${inc} <= 2`, inc <= 2], [`rev/1k ${rv} <= 1.2`, rv <= 1.2]);
  if (fam === 'headon') c.push([`incomplete ${inc}`, inc === 0], [`rev/1k ${rv} <= 1.2`, rv <= 1.2], [`worst ${wm} <= 8`, wm <= 8]);
  if (fam === 'fog') c.push([`incomplete ${inc}`, inc === 0], [`rev/1k ${rv} <= 0.8`, rv <= 0.8], [`worst ${wm} <= 5`, wm <= 5]);
  line(fam, c); }
console.log(ok ? 'PASS' : 'FAIL');
