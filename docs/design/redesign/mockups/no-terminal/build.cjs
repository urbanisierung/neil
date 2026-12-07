// No-terminal mockups: cloud sessions that Neil cannot follow (no PTY, no tail, no send).
// node build.cjs -> *.html + *.png (Playwright Chromium) ; blitz/*.png via tools/blitz-shot (see render at the end).
// Demo data only (invented names; fixture of ../round4/data.cjs with a "where" per session). Tokens: ../round4/tokens.cjs.
const fs=require('fs'),path=require('path'),assert=require('assert');const D=__dirname;
const {css}=require('../round4/tokens.cjs');const X=require('../round4/data.cjs');const {items,F,repos}=X;
const esc=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const m=c=>`<div class="m ${c}"></div>`,kbd=k=>`<kbd>${esc(k)}</kbd>`;
const kl=(k,l,off)=>`<span class="kl row${off?' off':''}">${kbd(k)}${l?`<span>${l}</span>`:''}</span>`;
const num=n=>n.toLocaleString('en-US');
const kt=k=>`<span class="kt row">${k=='ask'||k=='stuck'?m(k):''}${k}</span>`;
const pages={};
const page=(name,w,h,inner)=>{pages[name]={w,h,html:`<!doctype html><html><head><meta charset="utf-8"><title>${name}</title><style>:root{${css(0)};--mono:"JetBrains Mono","DejaVu Sans Mono",monospace}</style><link rel="stylesheet" href="stage.css"></head><body><div class="app" style="width:${w}px;height:${h}px">${inner}</div></body></html>`}};
// ---------- fixture C: fixture F, mostly cloud. 2,000 sessions: 1,760 cloud + 240 local. 40 asks: 30 on claude.ai + 10 here.
const C={...F,cloud:1760,local:240,askAway:30,askHere:10,opened:0};
items.forEach((it,i)=>{it.where=(it.kind=='ask'||it.kind=='stuck')?(i==2||i%4==3?'local':'cloud'):''});
assert.equal(items[0].where,'cloud');assert.equal(items[1].where,'cloud');assert.equal(items[2].where,'local');
const chk=S=>{assert.equal(S.askAway+S.askHere,S.k.ask);assert.equal(S.cloud+S.local,2000);return X.check(S,2000-S.opened)};chk(C); // opened items still wait in the fleet but are out of the queue total
// H: the two oldest cloud asks were opened on claude.ai (handed off). They leave "waiting" and are counted as "opened".
const H=chk({...C,total:73,oldest:'1d',k:{...C.k,ask:38},askAway:28,opened:2,prof:[['Work',F.prof[0][1]-2],F.prof[1]]});
// the Line (mid). Adds: asks split "(n here)", "opened" count, cloud source age.
function line(S,mode,o={}){const k=S.k,f=S.f;
 const nx=(o.next||[]).slice(0,1),rest=S.total-(o.onstage===0?0:1)-nx.length;
 const src=o.stale?`<span class="chip row fn">stale: cloud ${o.stale}</span>`:'';
 return `<div class="line row"><span class="neilbtn row fn">Neil <span class="xs">▾</span></span><span class="mode row">${mode}</span><div class="sep"></div>
 <span class="tot row fn">${S.total} waiting<span>· oldest ${o.stale?'≥ ':''}${S.oldest}</span></span>
 <span class="cnt row fn">${m('ask')}<b>${k.ask}</b> asks <span class="away">(${S.askHere} here)</span></span><span class="cnt row fn">${m('stuck')}<b>${k.stuck}</b> stuck</span><span class="cnt row fn">${kt('PR')}<b>${k.pr}</b></span><span class="cnt row fn">${kt('run')}<b>${k.run}</b></span><span class="cnt row fn">${kt('config')}<b>${k.config}</b></span>
 ${S.opened?`<span class="cnt row fn">${kt('opened')}<b>${S.opened}</b></span>`:''}
 <div class="sep"></div><span class="cnt row fn">${m('mov')}<b>${num(f.mov)}</b></span><span class="cnt row fn">${m('rev')}<b>${num(f.rev)}</b></span><span class="cnt row fn">${m('quiet')}<b>${num(f.quiet)}</b></span>${src}
 ${nx.length?`<div class="sep"></div><span class="row grow nw" style="gap:8px"><span class="faint">next</span>${nx.map(i=>`${kt(i.kind)}<span class="dim">${esc(i.title)} · ${i.repo} · ${i.where=='cloud'?'cloud · ':''}${i.age}</span><span class="faint">›</span>`).join('')}<span class="faint">+${rest}</span></span>`:'<span class="grow"></span>'}
 <div class="pill row fn">5h <b>62%</b> <span class="faint">·</span> 7d <b>31%</b></div></div>`}
const acts=(arr,note='',st='')=>`<div class="acts row" style="${st}">${arr.map(a=>kl(...a)).join('')}<span class="grow"></span>${note?`<span class="faint xs nw">${note}</span>`:''}</div>`;
const notice=h=>`<div class="notice row" style="width:520px">${h}</div>`;
const src=s=>`<span class="src row">${s}</span>`;
const ev=([t,s,h],i)=>`<div class="ev row${i?'':' first'}"><span class="t">${t}</span>${src(s)}<span class="nw grow">${h}</span></div>`;
const kv=([k,v])=>`<div class="kv row"><span class="k" style="width:76px">${k}</span><span class="nw">${v}</span></div>`;
const blkT=(cap,right,rows,st='')=>`<div class="blk col" style="gap:0;padding:8px 14px 2px;${st}"><div class="row" style="height:22px"><span class="cap">${cap}</span><span class="grow"></span><span class="faint xs row hk">${right}</span></div>${rows}</div>`;
const actBox=(rows,head,foot)=>`<div class="actbox" style="flex:none"><div class="tailhead row"><span class="cap">Activity</span><span class="faint xs grow nw">${head}</span><span class="faint xs row hk">newest first · ${kbd('/')} find</span></div><div class="col">${rows.map(ev).join('')}<div class="ev row faint xs">${foot}</div></div></div>`;
// ---------- 01, 02: Triage on a cloud ask. No tail exists. Evidence = recap + last message + activity + PR facts.
const act1=[
 ['Tue 14:02','cloud','<b>waiting for you</b> · requires action'],
 ['Tue 14:02','cloud','recap updated'],
 ['Tue 14:01','github','checks <span class="ok">5 of 5 passed</span> on <span class="mono xs">3f9c2ab</span> · 4m 44s'],
 ['Tue 13:56','github','pushed 1 commit · <span class="dim">Clippy: no warnings in auth</span>'],
 ['Tue 13:49','github','checks <span class="red">1 of 5 failed</span> · lint · on <span class="mono xs">a81d0e2</span>'],
 ['Tue 13:44','github','pushed 3 commits · <span class="dim">Dual-read: new table, then legacy</span> +2'],
 ['Tue 13:31','cloud','running'],
 ['Tue 13:30','cloud','waiting for you · permission'],
 ['Tue 13:30','neil','you opened it on claude.ai · it moved again after 40s'],
 ['Tue 13:12','github','PR <b>#482</b> opened · Rotate auth tokens · draft off'],
 ['Tue 13:10','github','pushed 5 commits · <span class="dim">Issue tokens from tokens_v2</span> +4'],
 ['Tue 12:41','github','branch <span class="mono xs">claude/rotate-auth-tokens</span> created · 3 commits'],
 ['Tue 12:20','cloud','running'],
 ['Tue 12:19','cloud','session created · origin web · routine none'],
];
const d1={it:items[0],branch:'claude/rotate-auth-tokens',
 recap:['Moved token issuance to the new <span class="mono sm">tokens_v2</span> table and added a dual-read path, so old tokens keep verifying while new ones are written in one place.','It stopped before the cleanup step because dropping the old table cannot be undone from the branch.'],
 last:'Every live token now reads from tokens_v2. The legacy table is only touched by the dual-read fallback and has had no writes for 14 minutes. Dropping it cannot be undone from this branch. <b>Drop the legacy token table?</b>',
 changed:[['src/auth/issue.rs',64,21],['src/auth/verify.rs',48,17],['migrations/0043_backfill_tokens.sql',92,0],['tests/auth/dual_read.rs',131,4]]};
const factsCloud=(o)=>blkT('Facts',o.stale?`cloud not checked for ${o.stale}`:'cloud checked 12s ago · github 41s ago',[
 ['State','<b>waiting for you</b> · requires action'],['Since','seen Tue 14:02 · ≥ 2d'],['Last event','Tue 14:02 · 2d ago'],
 ['Branch','<span class="mono xs">claude/rotate-auth-tokens</span>'],['PR','#482 · open · review not asked'],['Checks','<span class="ok">5 of 5 passed</span>'],['Diff','<span class="add">+612</span> <span class="del">−238</span> · 14 files'],['Origin','web · no routine · no parent']].map(kv).join('')
 +`<div class="kv row faint xs">Not reported by claude.ai: model, tokens, context, cost</div>`);
const changedBlk=d=>blkT('Changed',`from PR #482 · top ${d.changed.length} of 14`,d.changed.map(([p,a,r])=>`<div class="kv row"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono fn">+${a}</span><span class="del xs mono fn" style="width:30px;text-align:right">−${r}</span></div>`).join(''));
// the decision card of an ask that Neil cannot answer: no options, no Enter. One primary: open where it can be answered.
function awayCard(d,o={}){
 const q=o.notext?`<div class="qn">It waits for you. Neil could not read what it asks.</div><div class="sm dim">The transcript read failed at 14:03 (timeout). State and PR below are current.</div>`
  :`<div class="qn">${esc(d.it.needs)}</div><div class="sm dim">From its last message, read Tue 14:03. The options are on claude.ai.</div>`;
 const att=o.noattach?`<div class="row sm faint" style="height:24px">Attach here is not enabled for the Work login.</div>`
  :`<div class="opt row"><kbd>Shift+D</kbd><span class="grow nw">Attach here… <span class="faint">claude --cloud, in a pane</span></span></div>`;
 return `<div class="dec col"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Decision · on claude.ai</span><span class="grow"></span><span class="xs faint">waiting ≥ ${d.it.age}</span></div>${q}
 <div class="go row"><kbd>o</kbd><span class="grow nw">Open on claude.ai and answer there</span></div>${att}
 <div class="will row"><span class="b" style="color:var(--fg)">Neil cannot send to this session.</span><span>It is set aside when opened and returns if it still waits after 10 min.</span></div></div>`}
function triageCloud(S,d,o={}){
 const keys=[['o','open on claude.ai'],...(o.noattach?[]:[['Shift+D','attach here…']]),['g','next'],['z','snooze'],['Shift+O','PR beside'],['a','archive…'],['m','mute'],['p','pin'],['.','all actions'],[',','menu'],['Ctrl+P','find']];
 return line(S,'Triage',{next:items.slice(1,2),stale:o.stale})+`<div class="stage"><div class="phead row"><span class="pos fn">1 of ${S.total}</span>${m('ask')}<span class="ttl fn">${esc(d.it.title)}</span><span class="kt row">cloud</span><span class="dim sm nw">acme/api · Work · PR #482</span><span class="grow"></span><span class="faint xs fn">first: oldest ask · waiting ≥ 2d</span></div>
 <div class="body"><div class="main"><div class="blk col"><div class="row"><span class="cap">What it did</span><span class="grow"></span><span class="faint xs">recap from claude.ai · Tue 14:02</span></div>${d.recap.map((t,i)=>`<div class="prose${i?' dim':''}">${t}</div>`).join('')}</div>
 ${o.notext?'':`<div class="blk col"><div class="row"><span class="cap">Its last message</span><span class="grow"></span><span class="faint xs">read Tue 14:03 · redacted · the rest is on claude.ai</span></div><div class="prose">${d.last}</div></div>`}
 ${actBox(act1,d.branch+' · 14 of 14 events','Start of what Neil has seen. Neil has no terminal output for this session; it runs on claude.ai.')}
 <div class="row" style="gap:12px;align-items:flex-start">${blkT('Checks · 3f9c2ab','github 41s ago',[['lint','12s'],['build','48s'],['unit tests','1m 31s'],['integration tests','2m 04s'],['docs check','9s']].map(([n,t])=>`<div class="kv row"><span class="grow nw">${n}</span><span class="ok fn">passed</span><span class="faint xs mono fn" style="width:52px;text-align:right">${t}</span></div>`).join(''),'width:330px')}
 <div class="grow">${blkT('Commits · 12 ahead of main','newest 5 · '+kbd('Shift+O')+' PR beside','Clippy: no warnings in auth|Dual-read: new table, then legacy|Backfill tokens_v2 from legacy|Verify against tokens_v2 first|Issue tokens from tokens_v2'.split('|').map((t,i)=>`<div class="kv row"><span class="mono xs faint fn">${['3f9c2ab','a81d0e2','0c4e9d1','b77a012','41fe6c8'][i]}</span><span class="nw grow">${t}</span><span class="faint xs fn">Tue ${['13:56','13:44','13:44','13:44','13:10'][i]}</span></div>`).join(''))}</div></div></div>
 <div class="side">${factsCloud(o)}${changedBlk(d)}<div class="grow"></div>${awayCard(d,o)}</div></div>${acts(keys)}${o.over||''}</div>`}
page('01-triage-cloud-ask',1440,900,triageCloud(C,d1));
page('02-triage-cloud-ask-no-text-no-attach',1440,900,triageCloud(C,d1,{notext:true,noattach:true}));
// ---------- 03: Focus. Pane 1 = a running cloud session ("watch pane": no tab strip, no terminal). Pane 2 = its PR.
const act3=[
 ['14:40:22','cloud','<b>running</b> · last event 38s ago'],
 ['14:39','github','checks <b>running</b> · 3 of 5 done · on <span class="mono xs">77b1e4c</span>'],
 ['14:38','github','pushed 1 commit · <span class="dim">Fix fixture imports after the split</span>'],
 ['14:31','github','checks <span class="red">1 of 5 failed</span> · unit tests · on <span class="mono xs">c20aa91</span>'],
 ['14:27','github','pushed 2 commits · <span class="dim">Move read routes to router/read.rs</span> +1'],
 ['14:12','cloud','recap updated'],
 ['14:02','github','PR <b>#489</b> opened as draft · Split the router module'],
 ['14:01','github','pushed 4 commits · <span class="dim">Extract router/mod.rs</span> +3'],
 ['13:59','cloud','running'],
 ['13:58','cloud','waiting for you · permission'],
 ['13:58','neil','you opened it on claude.ai · it moved again after 25s'],
 ['13:44','github','branch <span class="mono xs">claude/split-router-module</span> created'],
 ['13:41','cloud','session created · origin routine <b>weekly-refactor</b>'],
];
const checks3=[['lint','passed','ok','12s'],['build','passed','ok','48s'],['docs check','passed','ok','9s'],['unit tests','running','','1m 02s'],['integration tests','queued','faint','—']];
const files3=[['src/router/mod.rs',38,412],['src/router/read.rs',164,0],['src/router/write.rs',141,0],['src/router/guard.rs',52,0],['tests/router/read.rs',9,7],['tests/router/write.rs',8,6]];
const stripW=`<div class="strip row"><span class="nw">cloud · running · last event 38s ago · checked 12s ago</span><span class="grow"></span><span class="nw">nothing new since 14:02</span></div>`;
const watchPane=`<div class="pane foc"><div class="pnh row"><span class="pn fn">1</span>${m('mov')}<span class="b nw">Split the router module</span><span class="kt row">cloud</span><span class="faint xs nw">acme/api · Work · no terminal: it runs on claude.ai</span></div>${stripW}
 <div class="body"><div class="main" style="padding:12px;gap:10px">
 <div class="state row">${m('mov')}<span class="w ok">Working</span><div class="col grow" style="gap:1px"><span class="sm nw">running for 41m · last event 38s ago</span><span class="xs faint nw">claude.ai at 14:40:48 · next check in 48s</span></div></div>
 <div class="blk col" style="padding:8px 12px"><div class="row"><span class="cap">What it did so far</span><span class="grow"></span><span class="faint xs">recap · 14:12</span></div><div class="prose sm">Split the 900-line router into read and write modules and moved the shared guards to <span class="mono xs">router/guard.rs</span>. Fixture imports broke in two test files; it is fixing them.</div></div>
 ${actBox(act3,'13 of 13 events','Start of what Neil has seen.')}
 ${blkT('Changed','from PR #489 · top 4 of 11',files3.slice(0,4).map(([p,a,r])=>`<div class="kv row"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono fn">+${a}</span><span class="del xs mono fn" style="width:36px;text-align:right">−${r}</span></div>`).join(''),'padding:8px 12px 2px')}</div>
 <div class="fcol">${blkT('Checks · 77b1e4c','github 22s ago',checks3.map(([n,w,c,t])=>`<div class="kv row"><span class="grow nw">${n}</span><span class="${c} fn">${w}</span><span class="faint xs mono fn" style="width:46px;text-align:right">${t}</span></div>`).join(''),'padding:8px 10px 2px')}
 ${blkT('Facts','1 of 2 · '+kbd(']'),[['PR','#489 · draft'],['Branch','<span class="mono xs">claude/split-router…</span>'],['Diff','<span class="add">+412</span> <span class="del">−377</span> · 11 files'],['Commits','7 · last 2m ago'],['Started','13:41 · routine'],['Asked you','1 time · 13:58']].map(([k,v])=>`<div class="kv row"><span class="k">${k}</span><span class="nw">${v}</span></div>`).join(''),'padding:8px 10px 2px')}
 ${blkT('State today','41m of 59m running',[['13:41','running','18m'],['13:58','waited for you','25s'],['13:59','running','41m']].map(([t,w,d])=>`<div class="kv row"><span class="faint xs mono fn">${t}</span><span class="grow nw">${w}</span><span class="faint xs fn">${d}</span></div>`).join(''),'padding:8px 10px 2px')}
 <div class="grow"></div><div class="blk col sm" style="padding:8px 10px;gap:4px"><span class="cap">To type into it</span><span class="dim">Open it on claude.ai. Attach here is offered when it stops.</span><div class="row" style="gap:8px;height:24px">${kbd('o')}<span>open on claude.ai</span></div></div></div></div>
 ${acts([['o','open on claude.ai'],['Shift+O','PR beside'],['r','check now'],['z','snooze'],['.','all actions (+3)'],[',','menu']],'','padding:0 10px;gap:12px')}</div>`;
const prPane=`<div class="pane"><div class="pnh row"><span class="pn fn">2</span>${kt('PR')}<span class="b nw">Split the router module #489</span><span class="faint xs nw">acme/api · draft · by the session in pane 1</span></div>
 <div class="main" style="padding:12px;gap:10px">${blkT('Files','6 of 11 · '+kbd('d')+' diff',files3.map(([p,a,r])=>`<div class="kv row"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono fn">+${a}</span><span class="del xs mono fn" style="width:36px;text-align:right">−${r}</span></div>`).join(''))}
 ${blkT('Commits','7','Fix fixture imports after the split|Move write routes to router/write.rs|Move read routes to router/read.rs|Shared guards in router/guard.rs|Extract router/mod.rs'.split('|').map((t,i)=>`<div class="kv row"><span class="mono xs faint fn">${['77b1e4c','c20aa91','5d0e7f1','19ac3b0','e4f8a22'][i]}</span><span class="nw grow">${t}</span><span class="faint xs fn">${['2m','13m','13m','39m','39m'][i]}</span></div>`).join(''))}
 <div class="blk col"><span class="cap">Description</span><div class="prose sm dim">Splits <span class="mono xs">router.rs</span> into read, write and guard modules. No behaviour change. Tests moved with their routes.</div></div><div class="grow"></div>
 <div class="dec okc col" style="background:var(--panel);border:1px solid var(--bd)"><div class="row" style="gap:8px"><span class="cap">Not ready</span></div><div class="sm dim">Draft. Checks are running. Nothing to approve yet.</div></div></div>
 ${acts([['d','diff'],['o','open on GitHub'],['f','start a session on it…'],['.','all actions']],'','padding:0 10px;gap:12px')}</div>`;
page('03-focus-cloud-running',1440,900,line(C,'Focus',{onstage:0,next:items.slice(0,1)})+`<div class="panes">${watchPane}${prPane}</div>`);
// ---------- 04: Sessions lens, a fleet that is mostly cloud. Peek of a cloud row: activity instead of a terminal tail.
const sname=X.name;const ages=['38s','1m','1m','2m','3m','5m','8m','11m','14m','17m','22m','25m','31m','40m','52m','1h','1h','2h','2h','3h','4h','5h','6h','7h'];
let ri=0;const isLocal=()=>(ri++%8)==5;let first=true;
const rowsOf=(r,v,M,R)=>{const o=[];const st=[['ask',v.need],['stuck',v.stuck],['mov',v.mov],['rev',v.rev],['quiet',v.quiet]];
 o.push(`<div class="sh row" style="border-top:1px solid var(--bd)"><span class="b fn">▾ acme/${r}</span><span class="grow"></span>${st.map(([k,n])=>`<span class="row fn faint xs" style="gap:4px">${m(k)}${n}</span>`).join('')}</div>`);
 o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${m('ask')} ${v.need} need you · ${m('stuck')} ${v.stuck} stuck — in the queue</div>`);
 for(let i=0;i<M;i++)o.push(['mov',i]);o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${v.mov-M} more moving</div>`);
 for(let i=0;i<R;i++)o.push(['rev',i+50]);o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${v.rev-R} more ready for review</div>`);
 o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${v.quiet} quiet · newest 14m</div>`);return o};
const srow=x=>{if(typeof x=='string')return x;const [mk,i]=x;const sel=first;first=false;const lo=!sel&&isLocal();return `<div class="r1 row${sel?' sel':''}" style="padding-left:14px">${m(mk)}<span class="grow nw${sel?' b':''}">${sel?'Split the router module':sname()}</span><span class="wh">${lo?'lo':'cl'}</span><span class="age" style="width:26px;text-align:right">${i>=50?['1d','1d','2d','2d','3d'][i-50]:ages[i%24]}</span></div>`};
const flat=[...rowsOf('api',repos.api,24,5),...rowsOf('web',repos.web,23,5),...rowsOf('infra',repos.infra,22,5)];const PER=33;assert.equal(flat.length,PER*3);
const cols=[0,1,2].map(i=>`<div class="lcol">${flat.slice(i*PER,(i+1)*PER).map(srow).join('')}</div>`).join('');
const peek=`<div class="peek"><div class="row" style="gap:8px">${m('mov')}<span class="ttl nw">Split the router module</span><span class="kt row">cloud</span></div><div class="dim sm nw">acme/api · Work · claude/split-router-module · PR #489 draft</div>
 <div class="state row" style="height:44px;background:var(--bg)">${m('mov')}<span class="ok b">Working</span><span class="sm nw grow">running for 41m · last event 38s ago</span><span class="faint xs fn">checked 12s ago</span></div>
 ${actBox(act3,'13 of 13','Enter opens the watch pane · no terminal for this session')}
 ${blkT('Checks · 77b1e4c','github 22s ago',`<div class="kv row"><span class="ok">3 passed</span><span>1 running · unit tests</span><span class="faint">1 queued</span></div>`)}
 ${blkT('Facts','',[['PR','#489 · draft · <span class="add">+412</span> <span class="del">−377</span> · 11 files'],['Started','13:41 · routine weekly-refactor'],['Not reported','model, tokens, context']].map(kv).join(''))}</div>`;
const shown=24+5+23+5+22+5;
page('04-lens-sessions-mostly-cloud',1440,900,line(C,'Sessions',{onstage:0,next:items.slice(0,1)})+`<div class="stage"><div class="lhead row"><span class="t">Sessions</span><span class="dim sm nw">2,000 · <b style="color:var(--fg)">1,760 cloud</b> (cl) · 240 local (lo) · ${C.k.ask} need you · ${C.k.stuck} stuck · ${C.f.mov} moving · ${C.f.rev} review · ${num(C.f.quiet)} quiet</span><span class="grow"></span><span class="faint xs row hk">cloud checked 12s ago · ${shown} rows · ${num(2000-shown)} folded · age = last event · ${kbd('v')} layout</span></div>
<div class="lbody">${cols}${peek}</div>
${acts([['Enter','open'],['o','open on claude.ai'],['Space','mark'],['a','archive…'],['z','snooze'],['h l','fold'],['/','filter'],['.','all actions'],[',','menu'],['Esc','back']],'no t on this row: no terminal')}</div>`);
// ---------- 05: sheet of states: watch-pane strip, notices, cards.
const cell=(lab,body,note)=>`<div class="cell row"><span class="sm b fn" style="width:170px">${lab}</span><div style="width:720px;flex:none;border:1px solid var(--bd)">${body}</div><span class="faint xs nw">${note}</span></div>`;
const st=(cls,h)=>`<div class="strip ${cls} row" style="border-bottom:none">${h}</div>`;
page('05-states-sheet',1440,530,`<div class="lhead row"><span class="t">No-terminal states</span><span class="dim sm">the 26 px strip of a watch pane, the notice, and the Line chip. The strip never shows the question.</span></div><div class="col">
${cell('watch · running',stripW.replace('class="strip row"','class="strip row" style="border-bottom:none"'),'idle state. Two ages, always: the session\'s last event and Neil\'s last check.')}
${cell('watch · quiet too long',st('stk',`${kt('stuck')}<span class="b nw">Split the router module</span><span class="nw">running, but no event for 2h 10m</span><span class="grow"></span>${kbd('o')}<span class="fn">open on claude.ai</span>`),'derived by Neil: "running" and no event for longer than the stuck limit.')}
${cell('watch · it asks',st('ask',`${kt('ask')}<span class="b nw">Split the router module</span><span class="nw">cloud · asked now · answer on claude.ai</span><span class="grow"></span>${kbd('o')}<span class="fn">open</span>${kbd('z')}<span class="fn">later</span>`),'this pane\'s own session. Plain keys: no terminal holds the keyboard.')}
${cell('arrival, other session',st('ask',`${kt('ask')}<span class="b nw">Typed error codes</span><span class="nw">acme/api · cloud · asked now</span><span class="grow"></span>${kbd('Ctrl+Shift+Enter')}<span class="fn">open here</span>${kbd('Ctrl+Shift+Z')}<span class="fn">later</span>`),'same chords as in a terminal pane. The short pane shows the away card.')}
${cell('opened on claude.ai',st('inf',`<span class="b fn">opened</span><span class="nw">Rotate auth tokens on claude.ai · set aside 10 min · returns if it still waits</span><span class="grow"></span>${kbd('Ctrl+Z')}<span class="fn">put back</span>`),'never "sent" or "delivered": Neil sent nothing.')}
${cell('answered there',st('oks',`<span class="b fn">moving again</span><span class="nw">Rotate auth tokens · answered on claude.ai · seen 14:44</span><span class="grow"></span>`),'shown when the next check sees the state change.')}
${cell('still waits',st('ask',`${kt('ask')}<span class="b nw">Rotate auth tokens</span><span class="nw">opened 10m ago · still waits · back in the queue</span><span class="grow"></span>${kbd('o')}<span class="fn">open again</span>`),'a hand-off is not an answer. The item comes back.')}
${cell('cloud not checked',st('stk',`<span class="b fn">stale</span><span class="nw">cloud states are 6m old · not signed in: run claude and /login</span><span class="grow"></span>${kbd('r')}<span class="fn">check now</span>`),'marks keep their last state; ages get "≥"; the Line shows the chip.')}
${cell('no link',st('',`<span class="nw">cloud · found on GitHub only · no claude.ai link · last push 3h ago</span><span class="grow"></span><span class="nw">${''}o is absent</span>`),'a row from GitHub discovery without a session id. No open key is drawn.')}
${cell('Line, cloud stale',`<div class="line row" style="border-bottom:none"><span class="tot row fn">75 waiting<span>· oldest ≥ 2d</span></span><span class="cnt row fn">${m('ask')}<b>40</b> asks <span class="away">(10 here)</span></span><span class="chip row fn">stale: cloud 6m</span><span class="grow"></span></div>`,'30 of the 40 asks are last-known. The 10 here are live.')}
</div>`);
// ---------- 06: handed off. Two cloud asks were opened; the stage is on the next item (a local ask); the Line counts "opened".
const it3=items[2];
page('06-after-hand-off',1440,900,line(H,'Triage',{next:items.slice(3,4)})+`<div class="stage"><div class="phead row"><span class="pos fn">1 of ${H.total}</span>${m('ask')}<span class="ttl fn">${esc(it3.title)}</span><span class="kt row">local</span><span class="dim sm nw">acme/infra · Work</span><span class="grow"></span><span class="faint xs fn">ask · waited 1d × 4</span></div>
 <div class="body"><div class="main"><div class="blk col"><span class="cap">Set aside · opened on claude.ai</span>
 ${[['Rotate auth tokens','acme/api','opened 14:43 · 20s ago','still waits at the last check (12s ago)'],['Bump dependencies','acme/web','opened 14:43 · 12s ago','not checked since']].map(([t,r,a,s],i)=>`<div class="tr row${i?'':' first'}">${kt('ask')}<span class="b fn" style="width:170px">${t}</span><span class="dim fn" style="width:80px">${r}</span><span class="fn" style="width:170px">${a}</span><span class="dim nw grow">${s}</span></div>`).join('')}
 <div class="row faint xs hk" style="height:24px">Not answered by Neil. Each returns to the queue if it still waits 10 min after it was opened. ${kbd('Ctrl+Z')} puts the last one back now.</div></div>
 <div class="tailbox"><div class="tailhead row"><span class="cap">Session tail</span><span class="faint xs grow nw">claude/cron-to-queues · local · this session has a terminal</span><span class="faint xs row hk">live · ${kbd('/')} search</span></div><div class="tailbody term">${[['f','~/acme/infra  claude/cron-to-queues  local  profile Work'],['u','> Migrate the cron jobs to the queue workers'],['f',''],['f','● Read(terraform/cron.tf)  212 lines'],['f','● Edit(terraform/queues.tf)  +96 -0'],['f','● Edit(terraform/cron.tf)  +0 -148'],['f','● Bash(terraform plan -out plan.bin)  12 to add, 0 to change, 9 to destroy'],['u','The plan removes 9 cron rules and adds 4 queues with 8 bindings.'],['u','Nothing is destroyed that holds data.'],['f',''],['q','? Apply the terraform plan?  (y/n)']].map(([c,t])=>`<div class="tl ${c}">${esc(t)||' '}</div>`).join('')}</div></div></div>
 <div class="side">${blkT('Facts','1 of 3 · '+kbd(']')+' more',[['Checks','4 of 4 passed'],['Context','37%'],['Tokens','88k in / 9k out'],['Branch','5 commits ahead of main']].map(kv).join(''))}<div class="grow"></div>
 <div class="dec col"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Decision</span><span class="grow"></span><span class="xs faint">asked 1d ago</span></div><div class="qn">${esc(it3.needs)}</div>
 <div class="row" style="gap:8px"><div class="grow"><div class="opt row"><kbd>y</kbd><span class="grow nw">Yes</span></div></div><div class="grow"><div class="opt row"><kbd>n</kbd><span class="grow nw">No</span></div></div></div>
 <div class="will row"><span class="b" style="color:var(--fg)">Nothing selected.</span>${kbd('y')}<span>or</span>${kbd('n')}<span>selects. Nothing is sent yet.</span></div></div></div></div>
 ${acts([['y','yes'],['n','no'],['Enter','send',true],['i','reply'],['t','terminal'],['g','next'],['z','snooze'],['f','follow up…'],['a','archive…'],['.','all actions'],[',','menu'],['Ctrl+P','find']])}
 ${notice(`<span class="inf b fn">opened</span><span class="nw grow">Bump dependencies on claude.ai · set aside 10 min</span>${kbd('Ctrl+Z')}<span class="fn dim">put back</span>`)}</div>`);
// ---------- 07: cloud cannot be checked and nothing else waits. Never "Nothing needs you."
const Zs=chk({total:0,oldest:null,k:{ask:0,stuck:0,pr:0,run:0,config:0},f:{mov:230,rev:330,quiet:1440},cloud:1760,local:240,askAway:0,askHere:0,opened:0,prof:[['Work',0],['Personal',0]]});
page('07-cloud-not-checked',1440,900,`<div class="line row"><span class="neilbtn row fn">Neil <span class="xs">▾</span></span><span class="mode row">Stale</span><div class="sep"></div><span class="tot row fn">0 known waiting<span>· cloud not checked for 6m</span></span><span class="chip row fn">stale: cloud 6m</span><div class="sep"></div><span class="cnt row fn">${m('mov')}<b>230</b></span><span class="cnt row fn">${m('rev')}<b>330</b></span><span class="cnt row fn">${m('quiet')}<b>1,440</b></span><span class="grow"></span><div class="pill row fn">5h <b>62%</b> <span class="faint">·</span> 7d <b>31%</b></div></div>
<div class="stage"><div class="body"><div class="main" style="padding:28px;gap:14px"><div style="font-size:20px;font-weight:700">Nothing known needs you — but 1,760 cloud sessions were not checked for 6 minutes.</div>
 <div class="dec warn col" style="max-width:760px"><div class="row" style="gap:8px"><span class="cap yel">Cloud list unavailable</span><span class="grow"></span><span class="xs faint">last ok 14:38 · next try 14:49</span></div><div class="qn">Not signed in: run claude and /login.</div>
 <div class="sm dim">Neil lists cloud sessions through the local claude program. Until it answers, the states of 1,760 sessions are last-known. The 240 local sessions and GitHub are live.</div>
 <div class="row" style="gap:14px">${kl('o','open a shell to sign in')}${kl('r','check now')}${kl(', s','sessions, last known')}</div></div>
 ${blkT('Last known, 6m old','by state',[['moving','212 cloud · 18 local'],['review','311 cloud · 19 local'],['quiet','1,237 cloud · 203 local'],['asked you','0 at 14:38']].map(kv).join(''),'max-width:760px')}</div></div>
 ${acts([['o','open the fix'],['r','check now'],['Ctrl+K','new session…'],['.','all actions'],[',','menu'],['Ctrl+P','find']])}</div>`);
// ---------- write + render (Chromium, then Blitz if the tool is built)
(async()=>{const {chromium}=require('playwright');const {execFileSync}=require('child_process');const b=await chromium.launch();const only=process.argv[2];
const BS=path.join(D,'../../../../../tools/blitz-shot/target/release/blitz-shot');const hasB=fs.existsSync(BS);
for(const [n,p] of Object.entries(pages)){if(only&&!n.includes(only))continue;const f=path.join(D,n+'.html');fs.writeFileSync(f,p.html);
 const pg=await b.newPage({viewport:{width:p.w,height:p.h},deviceScaleFactor:1});await pg.goto('file://'+f);
 const s=await pg.evaluate(()=>{let small=0,over=[];for(const e of document.querySelectorAll('.app *')){const c=getComputedStyle(e);if([...e.childNodes].some(c=>c.nodeType==3&&c.textContent.trim())&&parseFloat(c.fontSize)<11)small++}
  for(const e of document.querySelectorAll('.line,.acts,.phead,.strip,.pnh,.lhead,.ev,.kv,.go,.state'))if(e.scrollWidth>e.clientWidth+1)over.push(e.className+' '+e.scrollWidth+'>'+e.clientWidth+' '+e.textContent.slice(0,30));
  return {nodes:document.querySelectorAll('.app *').length,small,over}});
 await pg.screenshot({path:path.join(D,n+'.png')});await pg.close();
 let bl='blitz: not built';if(hasB)bl='blitz '+execFileSync(BS,[f,path.join(D,'blitz',n+'.png'),'--width',p.w,'--height',p.h,'--dark']).toString().trim();
 console.log(n,p.w+'x'+p.h,'elements',s.nodes,s.small?'TEXT<11: '+s.small:'',s.over.length?'OVERFLOW '+s.over.join(' | '):'','|',bl)}
await b.close()})();
