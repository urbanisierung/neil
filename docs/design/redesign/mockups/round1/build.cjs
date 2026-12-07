// Redesign round 1: three layout paradigms (Queue / Deck / Board). node build.cjs  (demo data only)
const fs=require('fs'),path=require('path');const D=__dirname;
const esc=s=>s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const m=c=>`<div class="m ${c}"></div>`,kbd=k=>`<kbd>${k}</kbd>`;
const kl=(k,l)=>`<span class="kl row">${kbd(k)}<span>${l}</span></span>`;
const tl=ls=>ls.map(([c,t])=>`<div class="tl ${c}">${esc(t)||'&nbsp;'}</div>`).join('');
const page=(title,body)=>`<!doctype html><html><head><meta charset="utf-8"><title>${title}</title><link rel="stylesheet" href="style.css"></head><body><div class="app">${body}</div></body></html>`;
const pill=`<div class="pill row"><span>5h <b style="color:var(--fg);font-weight:600">62%</b></span><span class="faint">·</span><span>7d <b style="color:var(--fg);font-weight:600">31%</b></span></div>`;

// ================= A: Queue =================
const A=(()=>{
const top=`<div class="topA row"><span class="badge">TRIAGE</span>
<span class="cnt row">${m('sq r')}<b>4</b> need you</span><span class="cnt row">${m('sq y')}<b>2</b> stuck</span><span class="cnt row">${m('g')}<b>12</b> moving</span><span class="cnt row">${m('ring')}<b>45</b> quiet</span>
<span class="dim grow nw" style="padding-left:8px"><span class="faint">next</span> › Bump dependencies · web · 1m › Migrate cron to queues · infra · 9m › Dark mode · web · 12m › <span class="faint">+3</span></span>
${pill}<span class="faint">cloud now</span></div>`;
const T=[['f','~/acme/api  claude/rotate-auth-tokens  cloud'],['u','> Rotate auth tokens: issue from the new table, keep reads working'],['f',''],['a','● Plan: 1) tokens_v2 table  2) issue from v2  3) dual-read  4) backfill  5) cleanup'],['f','● Read(src/auth/mod.rs)'],['f','● Grep("legacy_tokens" src/)  9 matches in 4 files'],['a','● Write(migrations/0042_tokens_v2.sql)  +38'],['g','● Bash(sqlx migrate run --dry-run)   ok'],['f',''],['f','● Read(src/auth/tokens.rs)'],['f','● Read(migrations/0042_tokens_v2.sql)'],['a','● Edit(src/auth/issue.rs)  +64 −21'],['a','● Edit(src/auth/verify.rs)  +48 −17  (dual-read: new table, then legacy)'],['a','● Write(migrations/0043_backfill_tokens.sql)'],['g','● Bash(cargo test -p auth)   running 61 tests ... ok'],['g','● Bash(cargo clippy -p auth -- -D warnings)   clean'],['f','● Bash(gh pr checks 482)   5 of 5 passed'],['u','Every live token now reads from tokens_v2. The legacy table is only'],['u','touched by the dual-read fallback and has had no writes for 14 minutes.'],['f',''],['y','? Drop the legacy token table?'],['dim','  1) Yes, drop it now   2) Keep it, add a deprecation migration   3) Keep both']];
const tfix=T.map(([c,t])=>[c==='dim'?'f':c,t]);
const opt=(k,t,s)=>`<div class="optA row ${s?'sel':''}">${kbd(k)}<span class="grow">${t}</span>${s?'<span class="acc">✓</span>':''}</div>`;
const body=`<div class="stage"><div class="sin">
<div class="row" style="gap:14px;align-items:center"><span class="faint xs mono fn">1 of 6</span>${m('sq r')}<span style="font-size:20px;font-weight:600">Rotate auth tokens</span><span class="dim" style="font-size:13px">acme/api · cloud · asked 4m ago · PR #482</span></div>
<div class="row" style="flex:1;min-height:0;gap:20px;align-items:stretch">
 <div class="col" style="flex:58;min-width:0;gap:14px">
  <div class="blk col"><span class="cap">What it did</span>
   <div style="font-size:14px;line-height:1.55;color:var(--fg)">Moved token issuance to the new <span class="mono" style="font-size:12px">tokens_v2</span> table and added a dual-read path, so old tokens keep verifying while new ones are written in one place.</div>
   <div class="dim" style="font-size:13px;line-height:1.55">Backfill migration is written and passes against a copy of staging. 14 files changed across auth, migrations and tests; no API shape changed.</div>
   <div class="dim" style="font-size:13px;line-height:1.55">It stopped before the cleanup step because dropping the old table cannot be undone from the branch.</div></div>
  <div class="col" style="flex:1;min-height:0;background:var(--term);border:1px solid var(--bd);border-radius:6px"><div class="row" style="height:26px;padding:0 12px;gap:8px;border-bottom:1px solid var(--bd)"><span class="cap">Session tail</span><span class="faint xs grow">claude/rotate-auth-tokens</span><span class="faint xs">live</span></div>
   <div class="term col" style="flex:1;padding:10px 14px;justify-content:flex-end;background:none">${tl(tfix)}</div></div>
 </div>
 <div class="col" style="flex:42;min-width:0;gap:14px">
  <div class="dec col"><div class="row" style="gap:8px">${m('sq r')}<span class="cap" style="color:var(--redfg)">Decision</span><span class="grow"></span><span class="xs faint">asked 4m ago</span></div>
   <div style="font-size:17px;font-weight:600;line-height:1.35;padding:2px 0 4px">Drop the legacy token table?</div>
   ${opt('1','Yes, drop it now')}${opt('2','Keep it, add a deprecation migration',1)}${opt('3','Keep both until next release')}
   <div class="row" style="gap:18px;padding-top:6px">${kl('Enter','send selected')}${kl('i','type a reply')}</div></div>
  <div class="blk col" style="gap:0;padding:12px 16px 6px"><span class="cap" style="padding-bottom:6px">Facts</span>
   <div class="kv2 row"><span class="k">Checks</span><span class="grn">✓</span><span>5/5 passed</span></div>
   <div class="kv2 row"><span class="k">Context</span><span>41%</span><div style="width:80px;height:4px;border-radius:2px;background:var(--bd2);display:flex;overflow:hidden"><div style="width:41%;background:var(--acc)"></div></div></div>
   <div class="kv2 row"><span class="k">Tokens</span><span>182k in / 24k out</span></div>
   <div class="kv2 row"><span class="k">Branch</span><span>12 commits ahead of main</span></div>
   <div class="kv2 row"><span class="k">Diff</span><span class="add">+612</span><span class="del">−238</span><span class="faint">14 files</span></div></div>
  <div class="blk col" style="gap:6px;padding:12px 16px"><span class="cap">Changed</span>
   ${[['src/auth/issue.rs',64,21],['src/auth/verify.rs',48,17],['migrations/0043_backfill_tokens.sql',92,0],['tests/auth/dual_read.rs',131,4]].map(([f,a,d])=>`<div class="row sm" style="gap:8px"><span class="mono xs dim grow nw">${f}</span><span class="add xs">+${a}</span><span class="del xs" style="width:30px;text-align:right">−${d}</span></div>`).join('')}</div>
  <div class="faint sm" style="padding:2px 4px">after you answer: next is <span class="dim">Bump dependencies</span></div>
 </div>
</div>
<div class="acts row">${[['y','yes'],['n','no'],['t','open terminal'],['z','snooze'],['s','skip'],['Space','all commands'],['/','find anything']].map(([k,l])=>kl(k,l)).join('')}<span class="grow"></span><span class="faint xs">decisions are sent to the session as typed</span></div>
</div></div>`;
return page('Queue',top+body)})();

// ================= B: Deck =================
const B=(()=>{
const pt=(n,mk,title,kind,extra='')=>`<div class="ptitle row"><span class="pn">${n}</span>${m(mk)}<span class="b nw">${title}</span><span class="faint nw grow">${kind}</span>${extra}</div>`;
const T=[['f','$ git switch -c claude/split-router'],['f','Switched to a new branch'],['f','$ claude'],['f',''],['f','$ claude --resume split-router'],['f','  Resumed session from 2h ago  ·  9 commits on branch'],['f',''],['f','Claude Code v2.4  ·  ~/acme/api  ·  claude/split-router'],['f',''],['u','> split the router module into read and write, keep the public paths'],['f',''],['a','● I will start by mapping the current route table.'],['f','● Read(src/router/mod.rs)  (412 lines)'],['f','● Grep("route(" src/)  31 matches in 6 files'],['a','● The table mixes GET and mutating routes. Plan:'],['dim','    1. src/router/read.rs   list, get, search'],['dim','    2. src/router/write.rs  create, update, delete'],['dim','    3. mod.rs keeps Router::new and merges both'],['dim','    4. move tests next to each module'],['f',''],['a','● Write(src/router/read.rs)  +96'],['a','● Write(src/router/write.rs)  +140'],['a','● Edit(src/router/mod.rs)  +22 −368'],['g','● Bash(cargo check -p api)'],['rr','    error[E0432]: unresolved import `crate::router::table`'],['rr','      --> src/handlers/list.rs:4:12'],['a','● Edit(src/handlers/list.rs)  +3 −3'],['g','● Bash(cargo check -p api)   Finished dev in 6.2s'],['g','● Bash(cargo test -p api router)'],['dim','    running 38 tests'],['dim','    test router::read::lists_by_org ... ok'],['dim','    test router::read::search_paginates ... ok'],['dim','    test router::write::create_returns_201 ... ok'],['dim','    test router::write::delete_is_idempotent ... ok'],['dim','    test router::nested::mounts_under_prefix ... ok'],['y','    test router::write::update_rejects_stale_etag ... running'],['f',''],['a','● Edit(tests/router/write.rs)  +9 −4'],['u','  Moving the remaining router tests next to their modules.'],['f','  Esc to interrupt  ·  12 files changed  ·  +310 −120']];
const tmap=T.map(([c,t])=>[c==='dim'?'f':c,t]);
const optB=(k,t,s)=>`<div class="optB row ${s?'sel':''}">${kbd(k)}<span class="grow">${t}</span></div>`;
const CM=[['18m','Fix the import paths','a41c9e2'],['36m','Add dark token set for charts','77b0d13'],['1h','Replace hard coded chart greys','c19e4aa'],['2h','Theme provider reads prefers-color-scheme','0e5f7b1'],['3h','Extract palette type','5d2a990'],['4h','Add theme toggle to settings','2fd81c3'],['5h','Scaffold dark token file','8a6e0b7'],['6h','Audit hard coded colours','d3f19a5']];
const pr=[['✓','Add request tracing','api','#471','1d','+212 −40','ok'],['✓','Paginate audit log','api','#476','5h','+148 −32','ok'],['○','Dark tokens for tables','web','#93','2h','+96 −12','run'],['✓','Retry with jitter','api','#488','2m','+54 −9','run'],['○','Paginate list endpoints','api','#479','7m','+187 −61','bad']];
const left=`<div class="pane foc" style="flex:55">${pt('1','g','Split the router module','terminal · local','<span class="mono xs faint">claude/split-router</span>')}
<div class="term col" style="flex:1;padding:10px 14px 0;justify-content:flex-end">${tl(tmap)}
<div class="row" style="height:34px;margin:8px 0 10px;padding:0 10px;border:1px solid var(--bd2);border-radius:6px;gap:8px;background:var(--bg)"><span class="acc">›</span><span class="u" style="color:var(--fg)">also update docs/routes.md</span><span style="width:7px;height:14px;background:var(--acc)"></span><span class="grow"></span><span class="faint xs">Enter send</span></div></div></div>`;
const brief=`<div class="pane" style="flex:1.15">${pt('2','r','Dark mode','brief · cloud','<span class="xs faint">acme/web · #91 · 12m</span>')}
<div class="col" style="padding:12px 14px;gap:10px;flex:1;min-height:0;overflow:hidden">
<div style="font-size:16px;font-weight:600;line-height:1.35">Asks you: which palette for the charts?</div>
<div class="col" style="gap:5px">${optB('1','Reuse the app dark tokens, desaturated 15%')}${optB('2','Dedicated chart palette, 8 hues, tuned for #0c0d10',1)}${optB('3','Keep the light palette, add a dark outline')}</div>
<div class="col" style="gap:4px"><span class="cap">Recap</span><div class="dim sm" style="line-height:1.5">Added a dark token set and a theme provider that follows the system setting. Cards, tables and nav are done; charts still use hard coded greys, which fail contrast on the dark background.</div></div>
<div class="col" style="flex:1;min-height:0;overflow:hidden"><span class="cap" style="padding-bottom:4px">Commits · 8</span>${CM.map(([a,s,h])=>`<div class="ln row"><span class="faint xs" style="width:30px;flex:none">${a}</span><span class="grow nw">${s}</span><span class="mono xs faint">${h}</span></div>`).join('')}</div>
</div></div>`;
const list=`<div class="pane" style="flex:1">${pt('3','b','PRs · needs me','list','<span class="xs faint">5 of 9</span>')}
<div class="col" style="flex:1;min-height:0;overflow:hidden">${pr.map(([r,t,rp,n,a,d,c],i)=>`<div class="row" style="height:34px;padding:0 12px;gap:10px;font-size:12px;border-bottom:1px solid var(--bd);${i===0?'background:var(--sel);box-shadow:inset 2px 0 0 var(--acc)':''}"><span class="${c==='ok'?'grn':c==='bad'?'red':'yel'}" style="width:10px;flex:none">${r}</span><span class="grow nw ${i===0?'b':''}">${t}</span><span class="faint xs" style="width:34px;flex:none">${rp}</span><span class="mono xs dim" style="width:34px;flex:none">${n}</span><span class="faint xs" style="width:24px;text-align:right;flex:none">${a}</span><span class="xs" style="width:78px;text-align:right;flex:none"><span class="add">${d.split(' ')[0]}</span> <span class="del">${d.split(' ')[1]}</span></span></div>`).join('')}
<div class="cap" style="padding:12px 12px 6px">Waiting on checks · 3</div>${[['Tighten CSP headers','web','#485','5m','+22 −3'],['Cache the avatar route','api','#486','3m','+61 −18'],['Port the router tests','api','#487','6m','+140 −96']].map(([t,rp,n,a,d])=>`<div class="row" style="height:28px;padding:0 12px;gap:10px;font-size:12px;color:var(--dim);border-top:1px solid var(--bd)"><span class="yel" style="width:10px;flex:none">○</span><span class="grow nw">${t}</span><span class="faint xs" style="width:34px;flex:none">${rp}</span><span class="mono xs" style="width:34px;flex:none">${n}</span><span class="faint xs" style="width:24px;text-align:right;flex:none">${a}</span><span class="xs faint" style="width:78px;text-align:right;flex:none">${d}</span></div>`).join('')}<div style="flex:1"></div><div class="row xs faint" style="height:28px;padding:0 12px;gap:12px;border-top:1px solid var(--bd)">${kl('j','down')}${kl('k','up')}${kl('Enter','open')}${kl('m','merge')}</div></div></div>`;
const wk=(l)=>`<div class="wkc">${l.map(([k,t])=>`<div class="row">${kbd(k)}<span>${t}</span></div>`).join('')}</div>`;
const pop=`<div class="wk col"><div class="row" style="gap:8px"><span class="mono acc b" style="font-size:12px">Space ›</span><span class="faint xs">which key</span><span class="grow"></span><span class="faint xs">Esc close</span></div>
<div class="row" style="align-items:flex-start;gap:20px;flex:1">${wk([['s','sessions'],['p','pull requests'],['w','workflows'],['f','feed'],['l','ledger'],['d','diary'],[',','settings']])}${wk([['g','next needs-you'],['n','new session'],['t','focus terminal'],['a','answer queue']])}${wk([['v','split right'],['h','split down'],['q','close pane'],['o','only this pane'],['1-9','go to pane']])}</div></div>`;
const cmd=`<div class="cmd row"><span class="badge">NORMAL</span><span class="acc mono">›</span><span class="faint grow">Space: commands   /: find   1-3: pane</span><span class="row" style="gap:12px"><span class="row" style="gap:5px">${m('sq r')}4</span><span class="row" style="gap:5px">${m('sq y')}2</span><span class="row" style="gap:5px">${m('g')}12</span><span class="dim">5h 62%</span></span></div>`;
return page('Deck',`<div class="deck">${left}<div class="col" style="flex:45;min-width:0;gap:1px;background:var(--bd2)">${brief}${list}</div></div>${cmd}${pop}`)})();

// ================= C: Board =================
const C=(()=>{
const top=`<div class="topC row"><span class="b">Fleet</span><span class="faint">· 63 sessions</span><div class="flt row">/ filter</div><span class="grow"></span>${pill}</div>`;
const hd=(n,c,mk,cls)=>`<div class="chd row">${m(mk)}<span class="cap ${cls||''}">${n}</span><span class="faint xs">${c}</span></div>`;
const card=(mk,t,sub,extra,cls)=>`<div class="cardC col ${cls||''}"><div class="row" style="gap:8px">${m(mk)}<span class="b nw grow">${t}</span></div><div class="dim xs nw" style="padding-left:16px">${sub}</div>${extra?`<div class="xs nw" style="padding-left:16px">${extra}</div>`:''}</div>`;
const needs=[['Dark mode','acme/web · cloud · 12m','Which palette for the charts?'],['Bump dependencies','acme/web · cloud · 1m','permission: npm audit fix'],['Migrate cron to queues','acme/infra · cloud · 9m','permission: terraform apply']];
const sel=`<div class="cardC col sel" style="gap:3px;padding:8px 10px 10px"><div class="row" style="gap:8px">${m('sq r')}<span class="b nw grow">Rotate auth tokens</span></div><div class="dim xs nw" style="padding-left:16px">acme/api · cloud · 4m · PR #482</div><div class="xs red" style="padding-left:16px;padding-bottom:5px">Drop the legacy token table?</div>
<div class="col" style="gap:4px"><div class="optC row">${kbd('1')}<span class="grow nw">Yes, drop it now</span></div><div class="optC row sel">${kbd('2')}<span class="grow nw">Keep, add deprecation migration</span></div><div class="optC row">${kbd('3')}<span class="grow nw">Keep both until next release</span></div></div></div>`;
const stuck=[['Paginate list endpoints','acme/api · cloud · 7m','CI failed: test (ubuntu) · #479'],['Fix flaky upload test','acme/api · local · 2h','no output for 2h']];
const moving=[['Split the router module','acme/api · local · now','claude/split-router'],['Port the router tests','acme/api · cloud · 6m'],['Retry with jitter','acme/api · cloud · 2m','#488 checks running'],['Announce the release','acme/web · cloud · 9m'],['Check release links','acme/web · cloud · 4m'],['Cache the avatar route','acme/api · cloud · 3m'],['Tighten CSP headers','acme/web · cloud · 5m'],['Backfill audit events','acme/infra · cloud · 8m']];
const ready=[['Add request tracing','acme/api · cloud · 1d','#471 ✓ 5/5 +212 −40'],['Paginate audit log','acme/api · cloud · 5h','#476 ✓ 4/4 +148 −32'],['Dark tokens for tables','acme/web · cloud · 2h','#93 ✓ 3/3 +96 −12'],['Rename config keys','acme/infra · cloud · 3h','#468 ✓ 2/2 +41 −41'],['Trim image sizes','acme/web · cloud · 6h','#465 ✓ 3/3 +18 −77'],['Upgrade axum','acme/api · local · 1d','#462 ✓ 5/5 +33 −29'],['Document webhooks','acme/web · cloud · 1d','#459 ✓ 3/3 +120 −4'],['Add health endpoint','acme/infra · cloud · 2d','#455 ✓ 2/2 +64 −0'],['Typed error codes','acme/api · cloud · 3d','#452 ✓ 5/5 +207 −88']];
const quiet=['Fix the import paths 18m','Refactor session store 25m','Update the changelog 31m','Rework onboarding copy 40m','Lazy-load charts 52m','Sort imports 1h','Fix timezone in exports 1h','Split billing webhooks 2h','Tighten token expiry 2h','Trim the mobile bundle 3h','Drop unused deps 3h','Add CODEOWNERS 4h','Cache the search index 5h','Normalize slugs 5h','Prune stale branches 6h','Rename db columns 7h','Add retry docs 9h','Clean up fixtures 10h','Improve 404 page 12h','Bump rust toolchain 14h','Fix tooltip focus 18h','Port legacy scripts 1d','Audit CI cache keys 1d','Tidy lockfile 2d'];
const more=n=>`<div class="moreC row">↓ ${n} more</div>`;
const cols=[
 [hd('Needs you',4,'sq r','red')+sel+needs.map(([t,s,x])=>card('sq r',t,s,`<span class="red">${x}</span>`,'r')).join('')],
 [hd('Stuck',2,'sq y','yel')+stuck.map(([t,s,x])=>card('sq y',t,s,`<span class="yel">${x}</span>`,'y')).join('')],
 [hd('Moving',12,'g')+moving.map(([t,s,x])=>card('g',t,s,x?`<span class="faint">${x}</span>`:'')).join('')+more(4)],
 [hd('Ready for review',9,'b')+ready.map(([t,s,x])=>card('b',t,s,`<span class="dim">${x}</span>`)).join('')],
 [hd('Quiet',36,'ring')+quiet.slice(0,22).map(q=>{const i=q.lastIndexOf(' ');return `<div class="qrow row">${m('ring')}<span class="nw grow">${q.slice(0,i)}</span><span class="xs">${q.slice(i+1)}</span></div>`}).join('')+more(14)]
];
const board=`<div class="board">${cols.map(c=>`<div class="bcol">${c[0]}</div>`).join('')}</div>`;
const T=[['f','● Edit(src/auth/verify.rs)  +48 −17  (dual-read)'],['g','● Bash(cargo test -p auth)   61 tests ... ok'],['f','● Bash(gh pr checks 482)   5 of 5 passed'],['u','Legacy table has had no writes for 14 minutes.'],['y','? Drop the legacy token table?']];
const peek=`<div class="peek"><div class="col" style="flex:1;min-width:0;padding:8px 16px 0;gap:4px"><div class="row" style="gap:8px;height:20px">${m('sq r')}<span class="b">Rotate auth tokens</span><span class="faint xs">acme/api · cloud · profile Work</span></div>
<div class="term col" style="flex:1;padding:6px 10px;border:1px solid var(--bd);border-radius:6px;margin-bottom:10px;justify-content:flex-end">${tl(T)}</div></div>
<div class="col" style="width:380px;flex:none;padding:12px 16px;gap:8px;border-left:1px solid var(--bd)"><span class="cap">Keys</span>
<div class="row" style="gap:14px;flex-wrap:wrap;row-gap:8px">${[['Enter','open'],['y','yes'],['n','no'],['i','reply'],['t','terminal'],['h/l','column'],['j/k','card']].map(([k,l])=>kl(k,l)).join('')}</div></div></div>`;
return page('Board',top+board+peek)})();

fs.writeFileSync(path.join(D,'a-queue.html'),A);fs.writeFileSync(path.join(D,'b-deck.html'),B);fs.writeFileSync(path.join(D,'c-board.html'),C);
(async()=>{const {chromium}=require('playwright');const b=await chromium.launch();
for(const n of ['a-queue','b-deck','c-board']){const p=await b.newPage({viewport:{width:1440,height:900},deviceScaleFactor:1});await p.goto('file://'+path.join(D,n+'.html'));await p.screenshot({path:path.join(D,n+'.png')});await p.close()}
await b.close()})();
