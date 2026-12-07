// Redesign round 2: Stage pages (01-04, 09-11). node build-stage.cjs  (demo data only)
const fs=require('fs'),path=require('path');const D=__dirname;
const esc=s=>s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const m=c=>`<div class="m ${c}"></div>`,kbd=k=>`<kbd>${esc(k)}</kbd>`;
const kl=(k,l)=>`<span class="kl row">${kbd(k)}<span>${l}</span></span>`;
const tl=ls=>ls.map(([c,t])=>`<div class="tl ${c}">${esc(t)||'&nbsp;'}</div>`).join('');
const tail=[['f','~/acme/api  claude/rotate-auth-tokens  cloud  profile Work'],['u','> Rotate auth tokens: issue from the new table, keep reads working'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Read(src/auth/mod.rs)  188 lines'],['f','● Grep("tokens" migrations/)  4 matches in 2 files'],['f','● Read(docs/auth.md)'],['u','I will add a v2 table first, then switch issuance, then dual-read.'],['f',''],['a','● Plan: 1) tokens_v2 table  2) issue from v2  3) dual-read  4) backfill  5) cleanup'],['f','● Read(src/auth/mod.rs)'],['f','● Grep("legacy_tokens" src/)  9 matches in 4 files'],['a','● Write(migrations/0042_tokens_v2.sql)  +38'],['g','● Bash(sqlx migrate run --dry-run)  ok'],['f',''],['f','● Read(src/auth/tokens.rs)'],['a','● Edit(src/auth/issue.rs)  +64 −21'],['a','● Edit(src/auth/verify.rs)  +48 −17  (dual-read: new table, then legacy)'],['a','● Write(migrations/0043_backfill_tokens.sql)'],['g','● Bash(cargo test -p auth)  running 61 tests ... ok'],['g','● Bash(cargo clippy -p auth -- -D warnings)  clean'],['f','● Bash(gh pr checks 482)  5 of 5 passed'],['u','Every live token now reads from tokens_v2. The legacy table is only'],['u','touched by the dual-read fallback and has had no writes for 14 minutes.'],['f',''],['y','? Drop the legacy token table?'],['f','1) Yes, drop it now  2) Keep it, add a deprecation migration  3) Keep both']];

function line({mode,counts,profile=true,next=true,usage='5h <b>62%</b> <span class="faint">·</span> 7d <b>31%</b>',open=false}){
 return `<div class="line row"><span class="neilbtn row fn${open?' open':''}">Neil <span class="xs">▾</span></span><span class="badge fn">${mode}</span>${counts}
 ${profile?`<span class="dim row fn" style="gap:6px">Work <span class="faint">·</span> Personal <div class="m sq r"></div><span class="red">1</span></span>`:''}
 <span class="dim grow nw" style="padding-left:6px">${next?`<span class="faint">next</span> › Bump dependencies · web · 1m › Migrate cron to queues · infra · 9m › <span class="faint">+3</span>`:''}</span>
 <div class="pill row fn">${usage}</div></div>`}
const cnt=(a,b,c,d)=>`<span class="cnt row fn">${m('sq r')}<b>${a}</b> need you</span><span class="cnt row fn">${m('sq yh')}<b>${b}</b> stuck</span><span class="cnt row fn">${m('g')}<b>${c}</b> moving</span><span class="cnt row fn">${m('ring')}<b>${d}</b> quiet</span>`;
const cntN=`<span class="cnt row fn">${m('sq r')}<b>4</b></span><span class="cnt row fn">${m('sq yh')}<b>2</b></span>`;
const acts=(arr,note='')=>`<div class="acts row">${arr.map(([k,l])=>kl(k,l)).join('')}<span class="grow"></span>${note?`<span class="faint xs">${note}</span>`:''}</div>`;
const tailK=[['.','all actions'],[',','menu'],['/','find']];
const page=(title,w,h,inner,cls='')=>`<!doctype html><html${cls?` class="${cls}"`:''}><head><meta charset="utf-8"><title>${title}</title><link rel="stylesheet" href="stage.css"></head><body><div class="app" style="width:${w}px;height:${h}px">${inner}</div></body></html>`;
const opt=(k,t,sel)=>`<div class="opt row${sel?' sel':''}"><kbd>${k}</kbd><span class="grow">${t}</span>${sel?'<span class="acc">✓</span>':''}</div>`;
const decision=`<div class="dec col"><div class="row" style="gap:8px">${m('sq r')}<span class="cap" style="color:var(--redfg)">Decision</span><span class="grow"></span><span class="xs faint">asked 4m ago</span></div>
 <div style="font-size:16px;font-weight:600;padding:2px 0 4px">Drop the legacy token table?</div>${opt('1','Yes, drop it now')}${opt('2','Keep it, add a deprecation migration',1)}${opt('3','Keep both until next release')}
 <div class="row" style="gap:18px;padding-top:4px">${kl('Enter','send selected')}${kl('i','type a reply')}</div></div>`;
const headA=n=>`<div class="phead row"><span class="faint xs mono fn">${n}</span>${m('sq r')}<span style="font-size:16px;font-weight:700">Rotate auth tokens</span><span class="dim sm">acme/api · cloud · Work · asked 4m ago · PR #482</span></div>`;
const tailBox=`<div class="tailbox"><div class="tailhead row"><span class="cap">Session tail</span><span class="faint xs grow">claude/rotate-auth-tokens</span><span class="faint xs">live</span></div><div class="tailbody term">${tl(tail)}</div></div>`;
const recap=`<div class="blk col"><span class="cap">What it did</span>
 <div style="font-size:14px;line-height:1.55">Moved token issuance to the new <span class="mono" style="font-size:12px">tokens_v2</span> table and added a dual-read path, so old tokens keep verifying while new ones are written in one place.</div>
 <div class="dim" style="font-size:13px;line-height:1.5">Backfill migration is written and passes against a copy of staging. 14 files changed across auth, migrations and tests; no API shape changed.</div>
 <div class="dim" style="font-size:13px;line-height:1.5">It stopped before the cleanup step because dropping the old table cannot be undone from the branch.</div></div>`;
const facts=`<div class="blk col" style="gap:0;padding:12px 14px 4px"><span class="cap" style="padding-bottom:6px">Facts</span>
 <div class="kv row"><span class="k">Checks</span><span class="grn">✓</span><span>5/5 passed</span></div>
 <div class="kv row"><span class="k">Context</span><span>41%</span><div class="bar" style="width:90px"><div style="width:41%"></div></div></div>
 <div class="kv row"><span class="k">Tokens</span><span>182k in / 24k out</span></div>
 <div class="kv row"><span class="k">Branch</span><span>12 commits ahead of main</span></div>
 <div class="kv row"><span class="k">Diff</span><span class="add">+612</span><span class="del">−238</span><span class="faint">14 files</span></div></div>`;
const prcard=`<div class="blk col" style="gap:10px"><div class="row" style="gap:8px"><span class="cap">Pull request</span><span class="grow"></span><span class="faint xs">acme/api</span></div>
 <div class="row" style="gap:8px"><span class="mono acc sm">#482</span><span class="b">Rotate auth tokens</span></div>
 <div class="row" style="gap:6px"><span class="step row"><span class="grn">✓</span>opened</span><span class="faint">›</span><span class="step row"><span class="grn">✓</span>checks</span><span class="faint">›</span><span class="step row"><span class="faint">○</span>review</span><span class="faint">›</span><span class="step row"><span class="faint">○</span>merge</span></div></div>`;
const ch=[['src/auth/issue.rs',64,21],['src/auth/verify.rs',48,17],['migrations/0043_backfill_tokens.sql',92,0],['tests/auth/dual_read.rs',131,4]];
const changed=`<div class="blk col" style="gap:2px;padding-bottom:6px"><div class="row"><span class="cap">Changed</span><span class="grow"></span><span class="faint xs">top 4 of 14</span></div><div class="tbl">${ch.map(([p,a,d])=>`<div class="tr row"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono">+${a}</span><span class="del xs mono" style="width:30px;text-align:right">−${d}</span></div>`).join('')}</div></div>`;
const A1=acts([['y','yes'],['n','no'],['t','terminal'],['g','next'],['z','snooze'],['o','open on claude.ai'],...tailK]);
const p01=(open=false)=>line({mode:'TRIAGE',counts:cnt(4,2,12,45),open})+`<div class="stage">${headA('1 of 6')}<div class="body"><div class="main">${recap}${tailBox}</div><div class="side">${decision}${facts}${prcard}${changed}<div class="faint sm" style="padding:0 2px">after you answer: <span class="dim">Bump dependencies</span></div></div></div>${A1}</div>`;

// 02 PR
const files=[['src/trace/mod.rs',84,0],['src/middleware/request_id.rs',41,12],['src/router/read.rs',18,9],['tests/trace/propagation.rs',44,0],['docs/tracing.md',13,0],['Cargo.toml',4,1],['src/main.rs',6,3],['src/router/write.rs',2,15]];
const sec=(cap,right,inner)=>`<div class="blk col" style="gap:4px;padding-bottom:6px"><div class="row"><span class="cap">${cap}</span><span class="grow"></span>${right}</div>${inner}</div>`;
const frow=([p,a,d])=>`<div class="tr row"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono" style="width:40px;text-align:right">+${a}</span><span class="del xs mono" style="width:36px;text-align:right">−${d}</span></div>`;
const commits=[['77b0d13','Propagate trace id through read router'],['c4e91aa','Add request_id middleware'],['5d02f7b','Add tracing module and config'],['e81b3c0','Document tracing headers']];
const checks=[['lint','12s'],['build','48s'],['unit tests','1m 31s'],['integration tests','2m 04s'],['docs check','9s']];
const p02=line({mode:'TRIAGE',counts:cnt(4,2,12,45)})+`<div class="stage"><div class="phead row"><span class="faint xs mono fn">4 of 6</span>${m('b')}<span style="font-size:16px;font-weight:700">Add request tracing</span><span class="dim sm">acme/api · #471 · opened 3d ago · head 77b0d13</span></div>
<div class="banner row"><b style="letter-spacing:.06em;font-size:11px">PULL REQUEST</b><span>· by mira-k · not yours · ready to approve — answer keys are off for this item</span></div>
<div class="body"><div class="main">
 ${sec('Description','',`<div style="font-size:13.5px;line-height:1.55;padding:4px 0">Adds a request id at the edge and propagates it through the read router so every log line and downstream call carries the same trace id.</div><div class="dim" style="font-size:13px;line-height:1.5">Tracing is off by default behind <span class="mono xs">TRACE_ENABLED</span>; overhead measured at under 1% on the read path.</div><div class="dim" style="font-size:13px;line-height:1.5;padding-bottom:6px">Includes propagation tests and a short docs page. No schema or migration changes.</div>`)}
 ${sec('Files','<span class="xs"><span class="faint">8 files</span> &nbsp;<span class="add mono">+212</span> <span class="del mono">−40</span></span>',`<div class="tbl">${files.map(frow).join('')}</div>`)}
 ${sec('Discussion','<span class="faint xs">2 comments</span>',`<div class="col" style="gap:10px;padding:6px 0"><div class="col" style="gap:2px"><div class="row xs" style="gap:8px"><span class="b">mira-k</span><span class="faint">3d ago</span></div><div class="dim" style="font-size:13px">Should the id honour an incoming X-Request-Id header? I kept it, but happy to drop it.</div></div><div class="col" style="gap:2px"><div class="row xs" style="gap:8px"><span class="b">acme-ci</span><span class="faint">2d ago</span></div><div class="dim" style="font-size:13px">Benchmarks attached: p99 +0.4ms on the read path.</div></div></div>`)}
 ${sec('Commits','<span class="faint xs">4</span>',`<div class="tbl">${commits.map(([s,t])=>`<div class="tr row"><span class="mono xs acc" style="width:62px">${s}</span><span class="grow nw sm">${t}</span><span class="faint xs">mira-k</span></div>`).join('')}</div>`)}
</div><div class="side">
 <div class="col" style="background:var(--grnbg);border:1px solid var(--grnbd);border-radius:6px;padding:14px;gap:6px"><div class="row" style="gap:8px"><span class="cap grn">Ready</span></div><div style="font-size:13.5px;line-height:1.5"><span class="grn b">✓ ready:</span> checks 5/5, 1 approval needed, no conflicts, up to date with main</div></div>
 <div class="blk col" style="gap:2px;padding-bottom:6px"><div class="row"><span class="cap">Checks</span><span class="grow"></span><span class="faint xs">5/5 passed</span></div><div class="tbl">${checks.map(([n,d])=>`<div class="tr row"><span class="grn">✓</span><span class="grow sm">${n}</span><span class="faint xs mono">${d}</span></div>`).join('')}</div></div>
 <div class="blk col"><span class="cap">Review</span><div class="row sm" style="gap:8px"><span>Requested from you</span><span class="faint">3d ago</span></div><div class="row sm" style="gap:8px"><span class="dim">Approvals</span><span class="b">0</span><span class="faint">· 1 needed</span></div></div>
 <div class="blk col" style="gap:2px;padding-bottom:6px"><span class="cap" style="padding-bottom:4px">Merge</span><div class="tbl"><div class="tr row"><span class="faint" style="width:80px">Base</span><span class="mono xs">main</span></div><div class="tr row"><span class="faint" style="width:80px">Method</span><span>squash</span></div><div class="tr row"><span class="faint" style="width:80px">Auto-merge</span><span class="dim">off</span></div></div></div>
 <div class="blk col"><span class="cap">Policy</span><div class="row" style="gap:6px;flex-wrap:wrap"><span class="pillt row">small diff</span><span class="pillt row">tests added</span><span class="pillt row">no migrations</span></div></div>
</div></div>${acts([['Shift+A','approve…'],['o','open on GitHub'],['s','start a session on it'],['g','next'],['z','snooze'],...tailK],'approve asks first and is pinned to 77b0d13')}</div>`;

// 03 split
const cli=[['f','claude  ~/acme/api  split-router-module  local'],['f','● Read(CLAUDE.md)'],['f','● Read(Cargo.toml)'],['f','● Bash(git status -sb)  clean, 0 ahead'],['f','● Bash(cargo check -p api)  ok  (baseline)'],['f','● Grep("router::" src/ tests/)  31 matches in 9 files'],['f',''],['u','> Split the router module into read and write halves; keep public paths stable'],['f',''],['a','● I will start by mapping what lives in src/router/mod.rs.'],['f','● Read(src/router/mod.rs)  412 lines'],['f','● Grep("pub fn" src/router/)  27 matches in 3 files'],['f','● Read(src/router/handlers.rs)'],['a','● Plan: 1) router/read.rs  2) router/write.rs  3) re-export from mod.rs  4) fix tests'],['f',''],['a','● Write(src/router/read.rs)  +148'],['a','● Write(src/router/write.rs)  +131'],['a','● Edit(src/router/mod.rs)  +14 −286  (pub use read::*, write::*)'],['g','● Bash(cargo check -p api)  ok'],['y','● Bash(cargo test -p api router)  2 failures'],['rr','    router::write::tests::rejects_stale_etag  panicked: no route /v1/items'],['rr','    router::read::tests::lists_with_cursor  panicked: no route /v1/items'],['f',''],['u','The two failures are test fixtures that import the old private'],['u','module path. Fixing the imports rather than the routes.'],['f',''],['a','● Edit(tests/router/fixtures.rs)  +6 −6'],['a','● Edit(src/router/read.rs)  +3 −1  (pub(crate) mount helper)'],['g','● Bash(cargo test -p api router)  44 passed'],['g','● Bash(cargo clippy -p api -- -D warnings)  clean'],['f',''],['u','Router is split: read.rs 148 lines, write.rs 131 lines, mod.rs 140.'],['u','Next: update docs/routing.md and open a PR.'],['f','']];
const t4=[['f','● Read(src/retry/mod.rs)'],['f','● Grep("retry" src/)  12 matches in 5 files'],['a','● Plan: 1) full jitter  2) cap at 30s  3) tests  4) docs'],['g','● Write(tests/retry/jitter.rs)  +38'],['g','● Bash(cargo test -p api retry)  17 passed'],['f','● Bash(gh pr checks 488)  3 of 5 done'],['g','● Edit(src/retry/backoff.rs)  +22 −5  (full jitter)'],['g','● Bash(cargo test -p api retry)  17 passed'],['f','● Read(docs/retry.md)'],['a','● Edit(docs/retry.md)  +9 −2'],['g','● Bash(git push)  ok'],['f','● Bash(gh pr checks 488 --watch)'],['u','Waiting on integration tests and docs check.']];
const chk3=[['✓','lint','12s'],['✓','build','51s'],['✓','unit tests','1m 18s'],['○','integration tests','running'],['○','docs check','queued']];
const f3=[['src/retry/backoff.rs',22,5],['src/retry/mod.rs',9,2],['tests/retry/jitter.rs',38,0],['docs/retry.md',9,2],['Cargo.toml',1,0]];
const p03=line({mode:'TERMINAL',counts:cnt(4,2,12,45)})+`<div class="panes">
 <div class="pane foc"><div class="pnh row"><span class="pn">1</span>${m('g')}<span class="b">Split the router module</span><span class="faint xs">terminal · local</span></div>
  <div class="tabs row"><span class="tab on row">agent</span><span class="tab row">zsh 1</span><span class="tab row">zsh 2</span><span class="tab row">history</span><span class="grow"></span><span class="faint xs">[Alt+T] new shell</span></div>
  <div class="strip row">${m('sq r')}<span><b>Rotate auth tokens</b> asks: Drop the legacy token table?</span><span class="grow"></span>${kbd('Ctrl+Shift+Space')}${kbd('g')}<span>go to it</span></div>
  <div class="term col" style="flex:1;min-height:0;padding:10px 14px;justify-content:flex-end">${tl(cli)}<div class="tl u" style="margin-top:6px;border:1px solid var(--bd2);border-radius:4px;padding:2px 8px;white-space:nowrap">&gt; <span class="cur"></span></div></div>
  <div class="acts row" style="padding:0 12px;gap:14px">${kl('Ctrl+Shift+T','leave terminal')}${kl('Ctrl+Shift+Space','menu')}${kl('Ctrl+Shift+C','copy')}</div></div>
 <div class="pane"><div class="pnh row"><span class="pn">2</span>${m('b')}<span class="b">Retry with jitter</span><span class="faint xs">pull request · #488</span></div>
  <div class="col" style="flex:1;min-height:0;padding:14px 16px;gap:12px">
   <div class="row" style="gap:8px;font-size:14px"><span style="color:var(--yel)">●</span><span class="b">Checks running: 3 of 5 done</span></div>
   ${sec('Checks','',`<div class="tbl">${chk3.map(([i,n,d])=>`<div class="tr row"><span class="${i==='✓'?'grn':'faint'}">${i}</span><span class="grow sm">${n}</span><span class="faint xs mono">${d}</span></div>`).join('')}</div>`)}
   ${sec('Files','<span class="xs faint">5 files</span>',`<div class="tbl">${f3.map(frow).join('')}</div>`)}
   <div class="tailbox"><div class="tailhead row"><span class="cap">Session tail</span><span class="faint xs grow">updated 4s ago</span></div><div class="tailbody term" style="padding:8px 12px">${tl(t4)}</div></div></div>
  <div class="acts row" style="padding:0 12px;gap:14px">${kl('t','terminal')}${kl('o','open')}${kl('Shift+M','auto-merge…')}${kl('.','all actions')}</div></div>
</div>`;

// 04 leader
const mc=(h,rows)=>`<div class="mcol"><div class="mh">${h}</div>${rows.map(([k,l])=>`<div class="row">${kbd(k)}<span>${l}</span></div>`).join('')}</div>`;
const p04=p01(true).replace(/<\/div><\/div>$/,'')+'';
const leader=`<div class="scrim" style="top:32px"></div><div class="menu"><div class="row" style="gap:10px"><kbd>,</kbd><span class="b">menu</span><span class="grow"></span><span class="faint xs">Esc close · type a key</span></div>
<div class="row" style="flex:1;align-items:flex-start;gap:18px;border-top:1px solid var(--bd);padding-top:2px">
${mc('Go',[['q','queue (6)'],['s','sessions (63)'],['p','pull requests (9)'],['w','workflows'],['f','feed (3 unread)'],['a','artifacts'],['l','ledger'],['d','diary'],['n','notices'],[',','settings']])}
${mc('Do',[['g','next item'],['k','new session…'],['r','resume session…'],['c','configure with Claude…'],['b','browser check…'],['u','run workflow…']])}
${mc('Panes',[['v','split right'],['x','close pane'],['o','only this pane'],['1 2 3','go to pane'],['i','facts on/off']])}
${mc('Neil',[['P','profile…'],['t','theme'],['+ −','zoom'],['?','help'],['h','what can I do']])}</div>
<div class="faint xs" style="border-top:1px solid var(--bd);padding-top:8px">old shortcuts still work: Ctrl+1..6, Ctrl+P, Ctrl+K, Shift+U …</div></div>`;

// 09 all clear
const away=[['14:52','g','Port the router tests opened PR #487','acme/api'],['14:31','g','Workflow nightly-deps finished: 3 sessions started','workflow'],['14:18','b','Add request tracing was merged by mira-k','acme/api #471'],['14:05','g','Retry with jitter: checks running','acme/api #488'],['13:40','ring','Schedule release-notes ran (ok)','schedule'],['13:22','ring','Fix the import paths went quiet','acme/web'],['13:09','b','acme/web: 2 new review requests','github']];
const moving=[['Split the router module','acme/api','● Bash(cargo test -p api router)  44 passed','12s'],['Retry with jitter','acme/api','● Bash(gh pr checks 488 --watch)','4s'],['Dark mode','acme/web','● Edit(src/theme/tokens.ts)  +38 −12','21s'],['Bump dependencies','acme/web','● Bash(pnpm up --latest)  14 updated','33s'],['Migrate cron to queues','acme/infra','● Write(queues/billing.tf)  +64','40s'],['Port the router tests','acme/api','● Read(tests/router/fixtures.rs)','18s']];
const bars=(l,p,r)=>`<div class="col" style="gap:6px"><div class="row sm"><span>${l}</span><span class="grow"></span><b>${p}%</b></div><div class="bar"><div style="width:${p}%"></div></div></div>`;
const p09=line({mode:'READY',counts:cnt(0,0,12,51),next:false})+`<div class="stage"><div class="body"><div class="main" style="padding:32px 28px 20px 32px;gap:18px">
 <div class="col" style="gap:6px"><div style="font-size:30px;font-weight:700">Nothing needs you.</div><div class="dim" style="font-size:14px">12 sessions are moving. Oldest check 40s ago.</div></div>
 <div class="blk col" style="padding:12px 16px 6px;gap:2px"><div class="row"><span class="cap">While you were away</span><span class="grow"></span><span class="faint xs">1h 12m</span></div><div class="tbl">${away.map(([t,c,s,src])=>`<div class="mrow row"><span class="mono xs faint" style="width:44px">${t}</span>${m(c)}<span class="grow nw">${s}</span><span class="faint xs">${src}</span></div>`).join('')}</div></div>
 <div class="blk col" style="padding:12px 16px 6px;gap:2px"><div class="row"><span class="cap">Moving now</span><span class="grow"></span><span class="faint xs">6 of 12</span></div><div class="tbl">${moving.map(([t,r,l,a])=>`<div class="mrow row" style="gap:10px">${m('g')}<span class="b nw" style="width:190px">${t}</span><span class="faint xs nw" style="width:80px">${r}</span><span class="mono xs dim grow nw">${esc(l)}</span><span class="faint xs">${a}</span></div>`).join('')}</div></div>
</div><div class="side" style="padding-top:32px"><div class="col" style="gap:8px"><span class="cap">Start</span>
 ${[['k','New session…'],['q','Queue'],['s','Sessions'],['p','Pull requests'],['w','Workflows']].map(([k,l])=>`<div class="big row">${kbd(k)}<span class="grow">${l}</span></div>`).join('')}</div>
 <div class="blk col" style="gap:12px;margin-top:6px"><span class="cap">Usage</span>${bars('5h',62)}${bars('7d',31)}<div class="faint xs">resets 22:52</div></div>
 <div class="blk col" style="gap:2px;padding-bottom:6px"><span class="cap" style="padding-bottom:4px">Scheduled next</span><div class="tbl"><div class="tr row"><span class="mono xs faint" style="width:48px">18:00</span><span class="grow sm">release-notes</span><span class="faint xs">acme/web</span></div><div class="tr row"><span class="mono xs faint" style="width:48px">02:00</span><span class="grow sm">nightly-deps</span><span class="faint xs">workflow</span></div><div class="tr row"><span class="mono xs faint" style="width:48px">Mon</span><span class="grow sm">dependency audit</span><span class="faint xs">acme/infra</span></div></div></div>
</div></div>${acts([['k','new session'],['s','sessions'],[',','menu'],['/','find']])}</div>`;

// 10 narrow
const p10=line({mode:'TRIAGE',counts:cntN,profile:false,next:false,usage:'5h <b>62%</b>'})+`<div class="stage">${headA('1 of 6').replace('acme/api · cloud · Work · asked 4m ago · PR #482','acme/api · cloud · asked 4m ago · PR #482')}<div class="main" style="flex:1;gap:14px">${decision}${tailBox}</div>${acts([['y',''],['n',''],['t','terminal'],['g','next'],['.','all actions'],[',','menu']])}</div>`;

const out={'01-triage-ask':[page('Triage ask',1440,900,p01()+'</div>'.slice(0,0)),0],};
const wrap=(h,t)=>page(t,1440,900,h);
const files2={
 '01-triage-ask':page('Triage ask',1440,900,p01()),
 '02-triage-pr':page('Triage PR',1440,900,p02),
 '03-focus-split':page('Focus split',1440,900,p03+`<div class="stage" style="display:none"></div>`.slice(0,0)),
 '04-leader':page('Leader menu',1440,900,p01(true)+leader),
 '09-all-clear':page('All clear',1440,900,p09),
 '10-triage-narrow-1024':page('Triage narrow',1024,768,p10),
 '11-triage-light':page('Triage light',1440,900,p01(),'light')};
(async()=>{const {chromium}=require('playwright');const b=await chromium.launch();
for(const [n,h] of Object.entries(files2)){fs.writeFileSync(path.join(D,n+'.html'),h);const w=n.includes('1024')?[1024,768]:[1440,900];
const p=await b.newPage({viewport:{width:w[0],height:w[1]},deviceScaleFactor:1});await p.goto('file://'+path.join(D,n+'.html'));await p.screenshot({path:path.join(D,n+'.png')});await p.close()}
await b.close()})();
