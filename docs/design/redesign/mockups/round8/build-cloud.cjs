// Redesign round 8, cloud pages 40-60 (F2: 2,000 sessions, 1,760 cloud + 240 local). node build-cloud.cjs [name-part]
// -> NN-name.html, NN-name.png (Chrome, dark), blitz/NN-name.png, stats-cloud.md, counts-cloud.md, unchanged.md. NO_BLITZ=1 skips Blitz.
// A page is written only when it differs from its latest earlier version (render.cjs).
// Demo data only (invented repos, invented people). Every printed count goes through n(); the build fails when two disagree.
// Own file: does not require the other build. Tokens come from round5/tokens.cjs.
const fs=require('fs'),path=require('path'),assert=require('assert');const D=__dirname;
const {css}=require('../round5/tokens.cjs');
const esc=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const m=c=>`<div class="m ${c}"></div>`,kbd=k=>`<kbd>${esc(k)}</kbd>`;
const kl=(k,l,off)=>`<span class="kl row${off?' off':''}">${kbd(k)}${l?`<span>${l}</span>`:''}</span>`;
const klg=(ks,l)=>`<span class="kl row">${ks.map(kbd).join('')}<span>${l}</span></span>`;
let LOCK=false;
const num=x=>x.toLocaleString('en-US');
const KM={ask:'ask',stuck:'stuck'};
const kt=k=>`<span class="kt row">${KM[k]?m(KM[k]):''}${k}</span>`;
const tl=ls=>ls.map(([c,t])=>`<div class="tl ${c}">${esc(t)||' '}</div>`).join('');
const cw=(t='CLOUD',c='')=>`<span class="cword row${c?' '+c:''}">${t}</span>`;
const pages={};
const page=(name,w,h,inner,o={})=>{regCheck(name);pages[name]={w,h,zoom:o.zoom||1,light:!!o.light,html:`<!doctype html><html${o.light?' class="light"':''}><head><meta charset="utf-8"><title>${name}</title><style>:root{${css(0)};--mono:"JetBrains Mono","DejaVu Sans Mono",monospace}:root.light{${css(1)}}</style><link rel="stylesheet" href="cloud.css"></head><body${o.zoom?` style="zoom:${o.zoom}"`:''}><div class="app" style="width:${w}px;height:${h}px">${inner}</div></body></html>`}};

// ---------- count registry (copied from round 5, extended with opened and "here").
let REG={};const COUNTS={};
const n=(key,val)=>{if(key in REG)assert.strictEqual(REG[key],val,`count "${key}" is printed as ${REG[key]} and as ${val} on one page`);REG[key]=val;return typeof val=='number'?num(val):val};
function regCheck(name){const r=REG;REG={};const has=k=>k in r;
 if(has('total')&&['ask','stuck','pr','run','config'].every(has))assert.equal(r.ask+r.stuck+r.pr+r.run+r.config+(r.neil||0),r.total,name+': kinds != total');
 if(has('sessions')&&['ask','stuck','mov','rev','quiet'].every(has))assert.equal(r.ask+r.stuck+r.mov+r.rev+r.quiet+(r.opened||0),r.sessions,name+': states + opened != sessions');
 if(has('cloudn')&&has('localn'))assert.equal(r.cloudn+r.localn,2000,name+': cloud + local != 2000');
 if(has('here')&&has('ask'))assert(r.here<=r.ask,name+': (h here) > asks');
 if(has('rest'))assert.equal(r.rest,r.total-r.onstage-r.shown,name+': +n != total - on stage - shown');
 if(has('posm'))assert.equal(r.posm,r.total,name+': "n of m" != total');
 COUNTS[name]=r}
const P=(S,i)=>`${i} of ${n('posm',S.total)}`;

// ---------- fixture F2 and its states. k = queue kinds, f = fleet states, opened = out of the total.
const F2={total:75,oldest:'≥ 2d',k:{ask:40,here:10,stuck:23,pr:9,run:2,config:1},f:{mov:210,rev:300,quiet:1427},opened:0,full:{ask:40,stuck:23}};
const S45={...F2,total:73,oldest:'1d',k:{...F2.k,ask:38},opened:2,full:{ask:38,stuck:23}};
const S47={...F2,total:74,k:{...F2.k,ask:39},opened:1,full:{ask:39,stuck:23}};
const S54={...F2,total:27,oldest:'1d',k:{ask:10,here:10,stuck:5,pr:9,run:2,config:1},full:{ask:40,stuck:23}};
const S56={...F2,total:74,k:{...F2.k,ask:39},f:{mov:210,rev:300,quiet:1428},full:{ask:39,stuck:23}};
[F2,S45,S47,S54,S56].forEach(S=>{const k=S.k;assert.equal(k.ask+k.stuck+k.pr+k.run+k.config,S.total);assert.equal(S.full.ask+S.full.stuck+S.f.mov+S.f.rev+S.f.quiet+S.opened,2000)});
// the queue, by rank. cloud = watched. age has ≥ for a cloud ask (its wait starts at Neil's first record of the state).
const Q=[
 {kind:'ask',title:'Rotate auth tokens',repo:'api',age:'≥ 2d',cloud:1},
 {kind:'ask',title:'Bump dependencies',repo:'web',age:'≥ 1d',cloud:1},
 {kind:'ask',title:'Migrate cron to queues',repo:'infra',age:'1d',cloud:0},
 {kind:'ask',title:'Dark mode',repo:'web',age:'≥ 19h',cloud:1},
 {kind:'ask',title:'Upgrade axum',repo:'api',age:'9h',cloud:0},
 {kind:'ask',title:'Typed error codes',repo:'api',age:'7h',cloud:0},
 {kind:'stuck',title:'Port retry queue',repo:'web',age:'≥ 21h',cloud:1},
 {kind:'ask',title:'Cache billing webhooks',repo:'infra',age:'≥ 6h',cloud:1},
 {kind:'stuck',title:'Fix export job',repo:'api',age:'5h',cloud:0},
 {kind:'PR',title:'Add request tracing #471',repo:'api',age:'1d',cloud:0},
 {kind:'ask',title:'Split cron runner',repo:'infra',age:'≥ 4h',cloud:1},
 {kind:'stuck',title:'Harden health checks',repo:'web',age:'≥ 3h',cloud:1},
];
const byT=t=>Q.find(x=>x.title==t);
const where=q=>q.cloud?'cloud':'';
const nxt=(q,cls)=>({q,cls});

// ---------- the Line (round6.md §4.8). cls: wide | mid | narrow | compact
function line(S,mode,cls,o={}){
 assert(o.onstage===0||o.onstage===1,'line(): onstage is 0 or 1');
 const k=S.k,f=S.f,wide=cls=='wide',mid=cls=='mid',narrow=cls=='narrow',compact=cls=='compact',other=k.pr+k.run+k.config;
 if(!o.nofleet)assert.equal(S.full.ask+S.full.stuck+f.mov+f.rev+f.quiet+(S.opened||0),2000,'Line: asks + stuck + moving + review + quiet + opened != 2,000');
 const c=(key,v,mark,word)=>`<span class="cnt row fn${v?'':' zero'}">${mark}<b>${n(key,v)}</b>${word||''}</span>`;
 const tot=`<span class="tot row fn">${n('total',S.total)} waiting${S.oldest?`<span>· oldest ${S.oldest}</span>`:''}</span>${o.chip?`<span class="chip row fn">${o.chip}</span>`:''}`;
 const hereTxt=k.here!=null&&k.here!==k.ask?` (${n('here',k.here)}${wide||mid?' here':''})`:'';
 const askW=(k.ask==1?' ask':' asks')+hereTxt;
 const kinds=compact?c('ask',k.ask,m('ask'),askW)+c('stuck',k.stuck,m('stuck'),' stuck')+((o.w||760)<700?`<span class="cnt row fn"><b>+${n('other',other)}</b></span>`:`<span class="cnt row fn"><b>+${n('other',other)}</b>:<b>${n('pr',k.pr)}</b> PR <b>${n('run',k.run)}</b> run <b>${n('config',k.config)}</b> config</span>`)
  :c('ask',k.ask,m('ask'),askW)+c('stuck',k.stuck,m('stuck'),' stuck')+c('pr',k.pr,kt('PR'))+c('run',k.run,kt('run'))+c('config',k.config,kt('config'));
 const opened=S.opened>0?c('opened',S.opened,kt('opened')):'';
 const fleet=(compact||narrow||o.nofleet)?'':`<div class="sep"></div>`+c('mov',f.mov,m('mov'),wide?' moving':'')+c('rev',f.rev,m('rev'),wide?' review':'')+c('quiet',f.quiet,m('quiet'),wide?' quiet':'');
 const src=o.stale?'':`<span class="cnt row fn">cloud ${S.cloud||'12s'}</span>`;
 const nn=wide||mid?1:0,nx=nn?(o.next||[]).slice(0,nn):[];
 n('onstage',o.onstage);
 const nextH=nx.length?(()=>{n('shown',nx.length);const q=nx[0];n('rest',S.total-o.onstage-nx.length);return `<div class="sep"></div><span class="row grow nw" style="gap:8px"><span class="faint">next</span>${kt(q.kind)}<span class="dim">${esc(q.title)}${wide?' · '+q.repo:''}${q.cloud?' · cloud':''} · ${q.age}</span><span class="faint">›</span><span class="faint">+${num(S.total-o.onstage-nx.length)}</span></span>`})():'<span class="grow"></span>';
 const usage=wide?`<div class="pill row fn">5h <b>62%</b> <span class="faint">·</span> 7d <b>31%</b></div>`:'';
 return `<div class="line row" style="gap:${wide?12:o.w&&o.w<760?8:10}px"><span class="neilbtn row fn">Neil <span class="xs">▾</span></span><span class="mode row">${mode}</span><div class="sep"></div>${tot}${kinds}${opened}${fleet}<div class="sep"></div>${src}${nextH}${usage}</div>`}
const acts=(arr,note='',st='')=>`<div class="acts row" style="${st}">${arr.map(a=>Array.isArray(a[0])?klg(...a):kl(...a)).join('')}<span class="grow"></span>${note?`<span class="faint xs nw">${note}</span>`:''}</div>`;
const notice=h=>`<div class="notice row">${h}</div>`;
const sec=(cap,right,inner,st='')=>`<div class="blk col" style="gap:2px;padding-bottom:4px;${st}"><div class="row" style="height:22px;gap:8px"><span class="cap">${cap}</span><span class="grow"></span><span class="xs faint nw">${right||''}</span></div>${inner}</div>`;
const kvs=rows=>`<div class="tbl">${rows.map(([k,v,dim,src],i)=>`<div class="hrow row${i?'':' first'}${dim?' faint':''}"${rowSrc([k,v,dim,src])?` data-src="${rowSrc([k,v,dim,src])}"`:''} style="${i?'':'border-top:none'}${dim?';height:auto;min-height:24px;padding:4px 0;overflow:visible':''}">${dim?`<span class="grow" style="white-space:normal">${k}</span>`:`<span class="k fn" style="width:78px;color:var(--faint)">${k}</span><span class="grow nw">${v}</span>`}</div>`).join('')}</div>`;
const add=x=>`<span class="add">+${x}</span>`,del=x=>`<span class="del">−${x}</span>`;

// ---------- watched-object blocks. Round 8 (H2): every row has a source (data-src: cloud | github | neil); a block head names each polled source of its rows, cloud first.
const AGE={cloud:'cloud 12s ago',github:'github 41s ago'};
const srcHead=ss=>['cloud','github'].filter(x=>ss.includes(x)).map(x=>AGE[x]).join(' · ');
const KEYSRC={State:'cloud',Since:'cloud','Last event':'cloud',Origin:'cloud',Branch:'cloud',PR:'github',Diff:'github',Checks:'github','Last push':'github'};
const rowSrc=r=>r[2]?(r[3]||'cloud'):(r[3]||KEYSRC[r[0]]);
const actRow=([t,s,x],i)=>`<div class="tr row${i?'':' first'}" data-src="${s}"><span class="mono xs faint fn" style="width:88px">${t}</span><span class="atag ${s} row">${s}</span><span class="grow nw">${x}</span></div>`;
const actBlk=(rows,nr,o={})=>sec('Activity',o.head||srcHead(rows.slice(0,nr).map(r=>r[1])),`<div class="tbl">${rows.slice(0,nr).map(actRow).join('')}</div><div class="foot row"><span>${nr>=rows.length?'Start of what Neil has seen.':`${nr} of ${rows.length} rows${LOCK?'':' · older rows with PgDn'}`}</span><span class="grow"></span>${LOCK?'':`${kbd('/')}<span>find</span>${kbd('PgDn')}<span>page</span>`}</div>`,o.st||'');
const chkRow=([s,nm,t],i,short)=>`<div class="tr row${short?'':' tall'}${i?'':' first'}" data-src="github"><span class="${s=='passed'?'ok':s=='failed'?'red':'faint'} xs fn" style="width:50px">${s}</span><span class="grow sm nw">${nm}</span><span class="faint xs mono fn">${t}</span></div>`;
const chkBlk=(rows,head,short)=>sec('Checks',head||'github 41s ago',`<div class="tbl">${rows.map((r,i)=>chkRow(r,i,short)).join('')}</div>`);
const comBlk=(rows)=>sec('Commits',`github 41s ago · newest ${rows.length}`,`<div class="tbl">${rows.map(([sha,msg,t],i)=>`<div class="tr row tall${i?'':' first'}" data-src="github"><span class="mono xs dim fn" style="width:58px">${sha}</span><span class="grow sm nw">${msg}</span><span class="faint xs fn">${t}</span></div>`).join('')}</div>`);
const chgBlk=(rows,nall,st='',tall)=>sec('Changed',`github 41s ago · top ${rows.length} of ${nall}`,`<div class="tbl">${rows.map(([p,a,d],i)=>`<div class="tr row${tall==1?' tall':''}${i?'':' first'}" data-src="github"${tall>1?` style="height:${tall}px"`:''}><span class="mono xs dim grow nw">${p}</span><span class="add xs mono" style="width:40px;text-align:right">+${a}</span><span class="del xs mono" style="width:40px;text-align:right">−${d}</span></div>`).join('')}</div>`,st);
const recapBlk=(paras,src,st='')=>sec('What it did',src,paras.map((t,i)=>`<div class="prose${i?' dim':''}" style="max-width:680px;padding:1px 0">${t}</div>`).join(''),st);
const lastBlk=(txt,read)=>{assert(txt.length<=500,'last message > 500 chars: '+txt.length);return sec('Its last message',`read ${read} · the rest is on claude.ai`,`<div class="msg" style="padding:2px 0 4px">${esc(txt)}</div>`)};
const factsBlk=(rows,head,o={})=>`<div class="blk col" style="gap:0;padding:8px 14px 2px;${o.st||''}"><div class="row" style="height:22px;gap:8px"><span class="cap">Facts</span><span class="grow"></span><span class="xs faint nw">${head||srcHead(rows.map(rowSrc))}</span></div>${kvs(rows)}</div>`;
const upnext=(items,o={})=>`<div class="blk col" style="gap:0;padding:8px 14px 4px"><div class="row" style="height:22px"><span class="cap">Up next</span><span class="grow"></span><span class="xs faint">read only · yields first</span></div>${items.map((q,i)=>`<div class="hrow row" style="${i?'':'border-top:none'};${o.two?'height:40px':''}">${kt(q.kind)}<span class="grow ${o.two?'col':'nw'}" style="${o.two?'gap:1px':''}"><span class="nw">${esc(q.title)}</span>${o.two?`<span class="faint xs nw">${q.repo} · ${q.cloud?'cloud':'here'} · ${q.age}</span>`:''}</span>${o.two?'':`<span class="faint xs fn">${q.repo} · ${q.cloud?'cloud':'here'} · ${q.age}</span>`}</div>`).join('')}</div>`;
const asideBlk=rows=>`<div class="blk col" style="gap:0;padding:8px 14px 4px"><div class="row" style="height:22px"><span class="cap">Set aside</span><span class="grow"></span><span class="xs faint">opened on claude.ai</span></div>${rows.map(([t,s,cl],i)=>`<div class="hrow row" style="${i?'':'border-top:none'}"><span class="grow nw b">${esc(t)}</span><span class="xs fn ${cl||'faint'}">${s}</span></div>`).join('')}</div>`;

// the away card: the strongest thing on the page
function awayCard(d,o={}){
 const unk=!d.q;
 const q=unk?'It waits for you. Neil could not read what it asks.':esc(d.q);
 const sub=unk?'claude.ai reported the state but not the question. The question is on claude.ai.':`From its last message, read ${d.read}. The options are on claude.ai.`;
 if(o.tight)return `<div class="dec away col" style="gap:6px;padding:8px 12px"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Answer on claude.ai</span><span class="grow"></span><span class="xs faint nw">waiting ≥ ${d.wait||'2d'}</span></div>
 <div class="qn" style="font-size:17px">${q}</div><div class="sm dim nw">${sub}</div>
 <div class="row" style="gap:8px"><div class="abtn row" style="flex:2;min-width:0;height:34px"><kbd>Enter</kbd><span class="grow nw">Open on claude.ai and answer there</span></div>${o.attach?`<div class="abtn2 row" style="flex:1;min-width:0;height:34px">${kbd('Shift+D')}<span class="nw">Attach here…</span></div>`:''}</div>
 <div class="sm dim nw">Neil cannot send to this session. Opening sets it aside for 10 min.</div></div>`;
 return `<div class="dec away col" style="gap:10px;padding:14px 16px${o.off?';opacity:.5;border-color:var(--bd)':''}"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Answer on claude.ai</span><span class="grow"></span><span class="xs faint nw">${o.opened?'opened 10m ago · ':''}waiting ≥ ${d.wait||'2d'}</span></div>
 <div class="qn" style="font-size:${unk?17:19}px">${q}</div><div class="sm dim">${sub}</div>
 <div class="abtn${o.off?' off':''} row"${o.cls=='narrow'?' style="white-space:normal;height:auto;min-height:48px;padding:8px 12px"':''}>${LOCK?'':kbd('Enter')}<span class="grow${o.cls=='narrow'?'':' nw'}">Open on claude.ai and answer there</span></div>
 ${o.attach?`<div class="abtn2 row">${LOCK?'':kbd('Shift+D')}<span>Attach here…</span><span class="mono faint xs">claude --cloud</span></div>`:o.noline?'':`<div class="sm faint">Attach here is not available for this login.</div>`}
 <div class="sm dim" style="white-space:normal">Neil cannot send to this session. Opening sets it aside for 10 min; it comes back if it still waits.</div></div>`}

function stuckCard(d){return `<div class="dec warn col" style="gap:10px;padding:14px 16px"><div class="row" style="gap:8px">${m('stuck')}<span class="cap yel">Failed on claude.ai</span><span class="grow"></span><span class="xs faint nw">stuck ≥ 21h</span></div>
 <div class="qn" style="font-size:19px">It stopped with an error.</div><div class="sm dim">claude.ai gives this reason:</div>
 <div class="mono sm" style="padding:8px 10px;border:1px solid var(--warnbd);border-radius:5px;background:var(--bg);white-space:normal">git push rejected: non-fast-forward on claude/port-retry-queue. Fetch first.</div>
 <div class="abtn row">${kbd('Alt+Enter')}<span class="grow nw">Open on claude.ai</span></div>
 <div class="sm dim" style="white-space:normal">Neil cannot restart it. A new session can start from its pull request.</div></div>`}
// ---------- demo content: Rotate auth tokens (cloud ask, known text)
const T1={title:'Rotate auth tokens',repo:'acme/api',profile:'Work',pr:'#482',q:'Drop the legacy token table?',read:'Tue 14:03',wait:'2d'};
const REC1=['Moved token issuance to the new <span class="mono sm">tokens_v2</span> table and added a dual-read path, so old tokens keep verifying while new ones are written in one place.','It stopped before the cleanup step because dropping the old table cannot be undone from the branch.'];
const MSG1='Every active token now reads from tokens_v2. The legacy table is only touched by the dual-read fallback and has had no writes for 14 minutes. Dropping it is the last step of the plan, and it cannot be undone from the branch. Before I do that, should I drop the legacy token table now, or keep it for one more release and add the drop to the follow-up migration? The options and the diff are on claude.ai.';
const ACT1=[['Thu 16:19','neil','cloud check: still waiting for you'],['Thu 08:41','github','mira-k commented on #482: “Fine by me once it goes.”'],['Wed 10:15','github','review requested from mira-k on #482'],['Tue 14:03','cloud','state changed: working → waiting for you'],['Tue 14:02','github','check docs check passed · 9s'],['Tue 14:01','github','check integration tests passed · 2m 04s'],['Tue 13:58','github','check unit tests passed · 1m 31s'],['Tue 13:52','github','check build passed · 48s'],['Tue 13:51','github','check lint passed · 12s'],['Tue 13:49','github','push a3f91c2 “Dual-read verify, backfill job”'],['Tue 13:31','cloud','edited src/auth/verify.rs and 3 more files'],['Tue 13:22','cloud','ran cargo test -p auth: 61 passed'],['Tue 13:12','github','pull request #482 opened as draft'],['Tue 12:58','cloud','edited migrations/0042_tokens_v2.sql'],['Tue 12:40','cloud','started on claude/rotate-auth-tokens'],['Tue 12:40','neil','first seen by Neil']];
const CHK1=[['passed','lint','12s · Tue 13:51'],['passed','build','48s · Tue 13:52'],['passed','unit tests','1m 31s · Tue 13:58'],['passed','integration tests','2m 04s · Tue 14:01'],['passed','docs check','9s · Tue 14:02']];
const COM1=[['a3f91c2','Dual-read verify, backfill job','Tue 13:49'],['5be07d1','Issue tokens from tokens_v2','Tue 13:31'],['91c4a08','Add backfill for tokens_v2','Tue 13:12'],['0d2e6f3','Create tokens_v2 table','Tue 12:58'],['c7a1b94','Plan: token rotation steps','Tue 12:44']];
const CH1=[['src/auth/issue.rs',64,21],['src/auth/verify.rs',48,17],['migrations/0043_backfill_tokens.sql',92,0],['tests/auth/dual_read.rs',131,4],['migrations/0042_tokens_v2.sql',38,0],['src/auth/mod.rs',18,6],['src/auth/tokens.rs',22,9],['docs/auth.md',12,3]];
const FACTS1=[['State','Waiting for you'],['Since','Tue 14:03 · ≥ 2d'],['Last event','Tue 14:03 · 2d ago'],['Branch','claude/rotate-auth-tokens'],['PR','#482 · draft · review not asked'],['Checks','5 of 5 passed'],['Diff',`${add(612)} ${del(238)} · 14 files`],['Origin','claude.ai · acme/api · Work'],['Not reported by claude.ai: model, tokens, context, cost','',1]];
// Dark mode (cloud ask, text unknown)
const T4={title:'Dark mode',repo:'acme/web',profile:'Work',pr:'#91',q:null,wait:'19h'};
const REC4=['Added a dark token set and a theme provider that follows the system setting. Cards, tables and nav are done.','Charts still use hard coded greys, which fail contrast on the dark background.'];
const ACT4=[['Thu 16:19','neil','cloud check: still waiting for you'],['Thu 15:20','github','review requested from ravi-t on #91'],['Thu 14:30','github','mira-k commented on #91: “Charts need a palette decision.”'],['Thu 14:12','github','check visual diff failed · 3m 40s'],['Thu 14:07','github','push 7e2b9c4 “Chart tokens, first pass” to claude/dark-mode'],['Thu 13:52','github','check unit tests passed · 1m 12s'],['Thu 13:41','github','check lint passed · 11s'],['Wed 21:30','neil','cloud check: waiting for you, seen for the first time'],['Wed 21:20','cloud','state changed: working → waiting for you'],['Wed 21:18','cloud','edited src/charts/theme.ts and 2 more files'],['Wed 20:55','github','push 3c1d8aa “Theme provider, nav, tables” to claude/dark-mode'],['Wed 20:31','cloud','ran npm test: 318 passed'],['Wed 19:48','github','pull request #91 opened as draft'],['Wed 19:20','cloud','edited src/theme/tokens.css'],['Wed 19:05','cloud','ran npm run lint: clean'],['Wed 19:02','cloud','read src/charts/ (11 files)'],['Wed 19:00','cloud','wrote the plan: 5 steps'],['Wed 18:57','cloud','started on claude/dark-mode'],['Wed 18:57','neil','first seen by Neil'],['Wed 18:50','github','branch claude/dark-mode created'],['Wed 18:49','cloud','session created from claude.ai'],['Wed 18:49','neil','not seen before this']];
const CHK4=[['passed','lint','11s · Thu 13:41'],['passed','build','52s · Thu 13:43'],['passed','unit tests','1m 12s · Thu 13:52'],['failed','visual diff','3m 40s · Thu 14:12']];
const COM4=[['7e2b9c4','Chart tokens, first pass','Thu 14:07'],['3c1d8aa','Theme provider, nav, tables','Wed 20:55'],['b4f20e7','Dark token set','Wed 19:20'],['1a9d3c6','Plan: dark mode steps','Wed 18:59'],['e05f7b2','Init branch','Wed 18:50']];
const CH4=[['src/charts/theme.ts',86,12],['src/theme/tokens.css',64,3],['src/theme/provider.tsx',41,0],['src/nav/Nav.tsx',18,9],['tests/theme.test.tsx',22,0],['src/charts/palette.ts',22,9],['src/components/Card.tsx',4,4],['src/components/Table.tsx',9,9],['src/charts/legend.tsx',6,2]];
const FACTS4=[['State','Waiting for you'],['Since','Wed 21:20 · ≥ 19h'],['Last event','Thu 14:12 · 2h ago'],['Branch','claude/dark-mode'],['PR','#91 · draft · review not asked'],['Checks','3 of 4 passed · 1 failed'],['Diff',`${add(186)} ${del(41)} · 9 files`],['Origin','claude.ai · acme/web · Work'],['Not reported by claude.ai: model, tokens, context, cost','',1]];

// ---------- Triage on a cloud ask. cls: mid | narrow | compact. Round 7: at mid the main area is two columns:
// left = What it did, Its last message, Activity; right = Changed, Checks, Commits. o.crows = Changed rows, o.rows = Activity rows.
const lockCard=k=>`<div class="lock col" style="gap:6px;padding:10px 12px"><div class="wrap">Keys are off. You typed <b class="mono">${esc(k)}</b>. Nothing was sent.</div><div class="row">${kl('Esc','turn keys on')}</div></div>`;
const runCard=()=>`<div class="dec away col runcard" style="gap:10px;padding:14px 16px"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Run locally · asked on claude.ai</span><span class="grow"></span><span class="xs faint nw">waiting ≥ 2d</span></div>
 <div class="mono sm" style="padding:8px 10px;border:1px solid var(--ctl);border-radius:5px;background:var(--bg);white-space:normal">cargo test -p api auth::dual_read -- --nocapture</div>
 <div class="abtn row">${kbd('Shift+S')}<span class="grow nw">Open a shell with it pasted…</span></div>
 <div class="abtn2 row">${kbd('Shift+X')}<span>Skip…</span></div>
 <div class="abtn2 row" style="background:var(--bg)">${kbd('i')}<span class="b">Write the result</span><span class="grow"></span><span class="faint xs nw">sent by ${kbd('Ctrl+Enter')}</span></div>
 <div class="sm dim" style="white-space:normal">Neil never runs it. The command is pasted, not run.</div></div>`;
function triageCloud(S,T,pos,cls,o={}){LOCK=!!o.lock;try{return triageCloud0(S,T,pos,cls,o)}finally{LOCK=false}}
function triageCloud0(S,T,pos,cls,o={}){
 const compact=cls=='compact',narrow=cls=='narrow';
 const D=T.D||(T.q?{ACT:ACT1,CHK:CHK1,COM:COM1,CH:CH1,NF:14,FACTS:FACTS1,REC:REC1,MSG:MSG1}:{ACT:ACT4,CHK:CHK4,COM:COM4,CH:CH4,NF:9,FACTS:FACTS4,REC:REC4,MSG:null});
 const why=o.why||(T.q?'here because: oldest ask (waiting ≥ 2d)':'here because: ask, waited ≥ 19h (asks weigh 4×)');
 const head=`<div class="phead row${o.stuck?' warnh':''}" style="${compact?'height:36px;padding:0 12px;gap:8px':''}"><span class="pos fn">${pos}</span>${o.stuck?m('stuck')+'<span class="kword row">STUCK</span>':m('ask')}<span class="ttl fn">${esc(T.title)}</span>${cw()}<span class="dim sm nw">${T.repo} · ${T.profile} · PR ${T.pr}</span><span class="grow"></span>${o.note?`<span class="xs fn" style="color:var(--yelfg)">${o.note}</span>`:''}${compact?'':`<span class="faint xs fn">${why}</span>`}</div>`;
 const card=o.lock?lockCard(o.lock)+awayCard(T,{attach:o.attach&&!o.nolineLock,noline:1,off:1,cls}):o.run?runCard():o.stuck?stuckCard(T):awayCard(T,{attach:o.attach,opened:!!o.note,cls,tight:o.tight});
 const keys=o.lock?[['Esc','unlock'],['Ctrl+Z','take back'],['Ctrl+Shift+Space','menu']]:o.run?[['Shift+S','open a shell with it…'],['Shift+X','skip…'],['i','write the result'],['Alt+Enter','open on claude.ai'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['.','all actions'],[',','menu']]
  :o.stuck?[['Alt+Enter','open on claude.ai'],['f','start a session on its PR…'],['Shift+O','PR beside'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['a','archive…'],['.','all actions'],[',','menu']]
  :[['Enter','open on claude.ai'],...(o.attach?[['Shift+D','attach here…']]:[]),['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['Shift+O','PR beside'],['a','archive…'],['.','all actions'],[',','menu']];
 const body=keys.slice(0,-2),pick=(arr)=>[...arr,['.','all actions'+(body.length-arr.length?` (+${body.length-arr.length})`:'')],[',','menu']];
 const ks=o.lock||o.run?keys:compact?pick([keys[0],...keys.slice(o.attach?2:1,o.attach?4:3)]):narrow?pick([...keys.slice(0,o.attach?4:3),['a','archive…']]):keys;
 const msg=D.MSG&&!o.nomsg?lastBlk(D.MSG,T.read):'';
 if(compact){
  return line(S,'Triage','compact',{onstage:1,...o.line})+`<div class="stage"><div class="watched col" style="flex:1;min-height:0">${head}<div class="main" style="padding:10px 12px;gap:8px">${card}${msg}${o.nolow?'':actBlk(o.act?o.act:D.ACT,o.rows||10,{st:'flex:1;min-height:0;overflow:hidden',foot:'Start of what Neil has seen.'})}</div></div>${acts(ks,'','padding:0 12px;gap:10px')}${o.over||''}</div>`}
 const side=narrow?340:440;
 const srcAt=T.q?'Tue 14:03':'Wed 21:20';
 let main;
 if(narrow)main=`${recapBlk(D.REC.slice(0,1),'claude.ai · '+srcAt)}${msg}${actBlk(D.ACT,o.rows||8,{st:'flex:1;min-height:0;overflow:hidden'})}`;
 else main=`<div class="row" style="gap:12px;align-items:stretch;flex:1;min-height:0"><div class="col grow" style="gap:12px;min-height:0">${recapBlk(D.REC,'claude.ai · '+srcAt)}${msg}${actBlk(o.act||D.ACT,o.rows||14,{st:'flex:1;min-height:0;overflow:hidden'})}</div>
  <div class="col" style="width:400px;flex:none;gap:12px;min-height:0">${chgBlk(D.CH.slice(0,o.crows||D.CH.length),D.NF,'flex:1;min-height:0;overflow:hidden',38)}${chkBlk(D.CHK)}${comBlk(D.COM)}</div></div>`;
 const right=narrow?`${factsBlk(D.FACTS,'',{st:''})}${card}`:`${factsBlk(D.FACTS)}${upnext(o.up||[Q[1],Q[2],Q[3]],{two:1})}${o.aside?asideBlk(o.aside):''}<div class="grow"></div>${card}`;
 return line(S,o.mode||'Triage',cls,{onstage:1,...o.line})+`<div class="stage${o.lock?' locked':''}"><div class="watched col" style="flex:1;min-height:0">${head}<div class="body"><div class="main" style="gap:${narrow?10:12}px">${main}</div><div class="side" style="width:${side}px;gap:${narrow?10:12}px">${right}</div></div></div>${acts(ks)}${o.over||''}</div>`}

// ---------- hosted ask (not watched): the round-5 look, for 45, 54, 56
const TAIL3=[['f','Claude Code'],['f','  cwd ~/acme/infra  branch claude/cron-to-queues'],['f','  local session  profile Work  model opus'],['f',''],['f','~/acme/infra  claude/cron-to-queues  local  profile Work'],['u','> Migrate the cron jobs to the queue runner, one job at a time'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Bash(git status -sb)  clean, 0 ahead'],['f','● Read(infra/cron/jobs.tf)  212 lines'],['f','● Read(docs/queues.md)  64 lines'],['f','● Read(infra/queues/README.md)  22 lines'],['f','● Grep("cron_job" infra/)  14 matches in 5 files'],['f','● Grep("lock_file" infra/cron/)  3 matches in 1 file'],['u','Fourteen jobs, three of them share a lock file. I will move the'],['u','independent ones first and keep the lock-file trio on cron.'],['f',''],['f','● Bash(terraform fmt -check)  ok'],['u','The queue runner module exists but has no consumers yet. Each job'],['u','needs a consumer, a dead-letter queue and an alarm.'],['f',''],['f','● Write(infra/queues/runner.tf)  +96'],['f','● Write(infra/queues/consumers.tf)  +54'],['f','● Write(infra/queues/alarms.tf)  +31'],['f','● Edit(infra/cron/jobs.tf)  +12 -58'],['f','● Bash(terraform init -backend=false)  ok'],['f','● Bash(terraform validate)  ok'],['f','● Bash(terraform plan -out plan.bin)  11 to add, 14 to destroy'],['f','● Bash(terraform show plan.bin | head -40)'],['u','The plan replaces 14 cron entries with 11 queue consumers and'],['u','touches no running instance. It is ready to apply to staging.'],['f',''],['q','? Apply the terraform plan?  (y/n)']];
const NOREL=()=>hostedFacts.some(([k,v])=>k=='PR'&&/^none/.test(v)); // one flag: it prints "PR none yet" and it takes the Shift+O chip away
const hostedFacts=[['State','Waiting for you'],['Last event','1d ago'],['Checks','2 of 2 passed'],['Context','37%'],['Tokens','141k in / 19k out'],['Branch','4 commits ahead of main'],['Diff',`${add(204)} ${del(70)} · 6 files`],['PR','none yet']];
const hostedCard=(o={})=>{const sel=o.sel,labs=['Yes','No'],ks2=['y','n'];
 const will=o.lock?`<div class="lock col" style="gap:6px"><div class="wrap">Keys are off. You typed ${kbd(o.lock)}. Nothing was sent.</div><div class="row">${kl('Esc','turn keys on')}</div></div>`
  :sel!=null?`<div class="will row"><span>Will send</span><span class="b" style="color:var(--fg)">${ks2[sel]} · ${labs[sel]}</span><span>to Migrate cron to queues</span><span class="grow"></span>${kl('Enter','send')}${kl('Esc','clear')}</div>`
  :`<div class="will row"><span class="b" style="color:var(--fg)">Nothing selected.</span><span>Nothing is sent yet.</span></div><div class="row hk">${kbd('i')}<span class="dim sm">type a reply instead</span></div>`;
 return `<div class="dec col"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Decision</span><span class="grow"></span><span class="xs faint">asked 1d ago</span></div><div class="qn">Apply the terraform plan?</div><div class="row" style="gap:8px">${[['y','Yes'],['n','No']].map(([k,t],i)=>`<div class="grow"><div class="opt row${sel===i?' sel':''}" style="${o.lock?'color:var(--faint);border-color:var(--bd)':''}"><kbd>${k}</kbd><span class="grow nw">${t}</span>${sel===i?'<span class="acc sm fn">selected</span>':''}</div></div>`).join('')}</div>${will}</div>`};
function hostedTriage(S,pos,o={}){
 const lk=!!o.lock;
 const acs=lk?[['Esc','unlock'],['Ctrl+Z','take back'],['Ctrl+Shift+Space','menu']]:[['y','yes'],['n','no'],['Enter','send',o.sel==null],['i','reply'],['t','terminal'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['Shift+O','PR beside'],['f','follow up…'],['a','archive…'],['.','all actions'],[',','menu']].filter(a=>!(NOREL()&&a[0]=='Shift+O'));
 return line(S,o.mode||'Triage','mid',{onstage:1,next:o.next,chip:o.chip,...o.line})+`<div class="stage${NOREL()?' norel':''}"><div class="phead row"><span class="pos fn">${pos}</span>${m('ask')}<span class="ttl fn">Migrate cron to queues</span><span class="dim sm nw">acme/infra · local · Work</span><span class="grow"></span><span class="faint xs fn">${o.why||'here because: oldest ask here (1d)'}</span></div>
 <div class="body"><div class="main">${recapBlk(['Moved 11 of the 14 cron jobs to the queue runner. Three jobs share a lock file and stay on cron for now.','The plan was validated; it touches no running instance.'],'')}<div class="tailbox"><div class="tailhead row"><span class="cap">Session tail</span><span class="faint xs grow nw">claude/cron-to-queues</span><span class="faint xs">live · </span>${kbd('/')}<span class="faint xs">search</span></div><div class="tailbody term">${tl(TAIL3)}</div></div></div>
 <div class="side" style="width:400px">${factsBlk(hostedFacts,'local · now')}${o.aside?'':chgBlk([['infra/queues/runner.tf',96,0],['infra/cron/jobs.tf',12,58],['infra/queues/consumers.tf',54,0],['infra/queues/alarms.tf',31,0]],6)}${upnext(o.up||[Q[3],Q[4],Q[5]],{two:!!o.aside})}${o.aside?asideBlk(o.aside):''}<div class="grow"></div>${hostedCard({lock:o.lock,sel:o.sel})}</div></div>${acts(acs)}${o.over||''}</div>`}

// ---------- shared pieces for panes
const sname=(()=>{const V=['Add','Fix','Refactor','Document','Speed up','Trim','Port','Rename','Cache','Split','Harden','Migrate','Tidy','Audit','Upgrade'],O=['rate limiter','export job','login form','search index','billing webhooks','avatar route','audit log','config loader','session store','retry queue','image resizer','feature flags','email templates','cron runner','health checks','CSV import','token expiry','error pages','metrics exporter','release notes'];let i=0;return()=>{const j=(i++*7+3)%300;return V[j%15]+' '+O[(j*13+Math.floor(j/15))%20]}})();
const files3=[['src/router/read.rs',148,0],['src/router/write.rs',131,0],['src/router/mod.rs',14,286],['tests/router/fixtures.rs',6,6]];
const chk3=[['passed','lint','12s'],['passed','build','51s'],['passed','unit tests','1m 18s'],['running','integration tests','2m'],['queued','docs check','']];
const prPane=(num_,o={})=>`<div class="pane"><div class="pnh row"><span class="pn fn">${num_}</span>${kt('PR')}<span class="b nw">${o.title||'Split the router module'}</span><span class="faint xs nw">${o.id||'#489'} · draft</span></div>
 <div class="col" style="flex:1;min-height:0;padding:12px 14px;gap:10px;overflow:hidden"><div class="row b" style="gap:8px;font-size:14px">${m('pend')}${o.head||'Checks running: 3 of 5 done'}</div>
 ${sec('Description','',`<div class="prose" style="padding:2px 0;max-width:none">${o.desc||'Splits the router into read, write and nested modules. Behaviour is unchanged; 44 router tests pass.'}</div>`)}
 ${chkBlk(o.chk||chk3,'')}
 ${sec('Files',`<span class="xs faint">4 files · <span class="add mono">+299</span> <span class="del mono">−292</span></span>`,`<div class="tbl">${(o.files||files3).map(([p,a,d],i)=>`<div class="tr row${i?'':' first'}"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono" style="width:40px;text-align:right">+${a}</span><span class="del xs mono" style="width:44px;text-align:right">−${d}</span></div>`).join('')}</div>`)}
 <div class="blk col"><span class="cap">Review</span><div class="sm dim">Not requested yet. It is a draft.</div></div>
 ${o.more||''}</div></div>`;

// ---------- PAGES

page('40-triage-cloud-ask',1440,900,triageCloud(F2,T1,P(F2,1),'mid',{attach:1,rows:16,line:{next:[Q[1]]}}));
page('41-triage-cloud-ask-no-text-no-attach',1440,900,triageCloud(F2,T4,P(F2,4),'mid',{attach:0,rows:22,up:[Q[4],Q[5],Q[6]],line:{next:[Q[4]]}}));

// ---------- the watch pane (round6.md §4.5). Running session "Split the router module"; no tab strip, no grid, no cursor.
const ACTW=[['Thu 16:20','neil','cloud check: working'],['Thu 16:19','cloud','ran cargo test -p api router: 44 passed'],['Thu 16:17','cloud','edited tests/router/fixtures.rs'],['Thu 16:14','github','check unit tests passed · 1m 18s'],['Thu 16:12','github','check build passed · 51s'],['Thu 16:11','github','check lint passed · 12s'],['Thu 16:10','github','push 4d7c0e9 “Split read and write routers”'],['Thu 16:08','cloud','edited src/router/mod.rs'],['Thu 16:05','cloud','created src/router/write.rs'],['Thu 16:02','cloud','created src/router/read.rs'],['Thu 15:58','cloud','ran cargo check -p api: ok'],['Thu 15:52','cloud','read src/router/mod.rs (302 lines)'],['Thu 15:47','github','pull request #489 opened as draft'],['Thu 15:45','cloud','read CLAUDE.md'],['Thu 15:41','cloud','wrote the plan: 4 steps'],['Thu 15:39','cloud','started on split-router-module'],['Thu 15:39','neil','first seen by Neil'],
 ['Thu 15:31','github','branch split-router-module created'],['Thu 15:30','cloud','session created from claude.ai'],['Thu 15:30','neil','not seen before this'],['Thu 14:12','github','pull request #486 merged to main'],['Thu 13:40','github','push 91b2c3d “Bump tower to 0.5” to main'],['Thu 13:02','github','check docs check passed on main · 9s'],['Thu 12:15','github','push 02ad9f7 “Fix pagination docs” to main']];
const CHW=[['src/router/read.rs',148,0],['src/router/write.rs',131,0],['src/router/mod.rs',14,286],['tests/router/fixtures.rs',6,6]];
const watchPane=(num_,o={})=>{const wide=o.wide;return `<div class="pane foc watched" style="flex:${o.flex||3}"><div class="pnh row"><span class="pn fn">${num_}</span>${m('mov')}<span class="b nw">Split the router module</span>${cw()}<span class="faint xs nw">acme/api · Work · runs on claude.ai</span></div>
 <div class="strip row"><span class="nw">cloud 12s ago · github 41s ago · checks every 60s</span><span class="grow"></span>${kbd('r')}<span class="fn">check now</span></div>
 <div class="stblock row">${m('mov')}<span class="state ok fn">Working</span><span class="dim nw">running for 41m · since Thu 15:39 · last event 38s ago</span></div>
 <div class="body"><div class="main" style="padding:12px 16px;gap:12px">${recapBlk(['Splitting the router into read, write and nested modules. Read and write are moved; nested is next.','All 44 router tests pass on the branch. The pull request is a draft.'],'claude.ai · Thu 16:19')}
 ${actBlk(ACTW,o.rows||14,{st:'flex:1;min-height:0;overflow:hidden',foot:'Start of what Neil has seen.'})}${chgBlk(CHW,4,'')}</div>
 <div class="side" style="width:350px;padding:12px 14px 12px 12px;gap:12px">${chkBlk(chk3,'github 41s ago')}${factsBlk([['Branch','split-router-module'],['PR','#489 · draft'],['Diff',`${add(299)} ${del(292)}`],['Not reported by claude.ai: model, tokens, context, cost','',1]])}
 ${sec('State today','from Neil\'s record · since 06:00',`<div class="row" style="gap:2px;padding:4px 0 6px"><div class="tbar" style="width:128px;background:var(--green)"></div><div class="tbar" style="width:14px;background:var(--red)"></div><div class="tbar" style="width:74px;background:var(--grey)"></div></div>${[['Working','3h 12m'],['Waiting for you','24m'],['Idle','1h 36m']].map(([a,b])=>`<div class="hrow row"><span class="grow">${a}</span><span class="faint mono xs">${b}</span></div>`).join('')}`)}
 <div class="blk col" style="gap:6px"><span class="cap">To type into it</span><div class="row" style="gap:6px">${kbd('Alt+Enter')}<span class="sm">open on claude.ai</span></div><div class="faint xs" style="white-space:normal">Attach here is offered when it stops.</div></div></div></div></div>`};
const watchActs=acts([['Alt+Enter','open on claude.ai'],['Shift+O','PR beside'],['r','check now'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['a','archive…'],['.','all actions'],[',','menu']]);
const diffBox=(file,ls)=>`<div class="tailbox"><div class="tailhead row"><span class="cap">Diff</span><span class="faint xs grow nw">file 1 of 3 · ${file}</span><span class="faint xs row hk">${kbd('PgDn')} more</span></div><div class="tailbody term" style="justify-content:flex-start">${tl(ls.map(([c,t])=>[c=='d'?'q':c,t]))}</div></div>`;
const diffBlk=`<div class="tailbox"><div class="tailhead row"><span class="cap">Diff</span><span class="faint xs grow nw">file 1 of 4 · src/router/read.rs</span><span class="faint xs row hk">${kbd('PgDn')} more</span></div><div class="tailbody term" style="justify-content:flex-start">${tl([['f','@@ src/router/read.rs  148 added'],['u','+pub(crate) fn mount(router: Router) -> Router {'],['u','+    router'],['u','+        .route("/v1/items", get(list_items))'],['u','+        .route("/v1/items/:id", get(get_item))'],['u','+        .route("/v1/search", get(search))'],['u','+}'],['f',''],['u','+async fn list_items(Query(q): Query<Cursor>) -> Result<Json<Page>> {'],['u','+    let page = store::list(q.after, q.limit).await?;'],['u','+    Ok(Json(page))'],['u','+}'],['f',''],['u','+async fn get_item(Path(id): Path<ItemId>) -> Result<Json<Item>> {'],['u','+    store::get(id).await.map(Json)'],['u','+}']])}</div></div>`;
page('42-watch-pane-running',1440,900,line(F2,'Focus','mid',{onstage:0,next:[Q[0]]})+`<div class="panes">${watchPane(1,{flex:3,rows:15})}${prPane(2,{flex:2,more:diffBlk})}</div>`+watchActs);

// ---------- 51: three panes at 1920: watch, PR, queue
const qrows=(()=>{const out=[...Q.map(q=>({...q}))];const ks=['ask','ask','stuck','ask','PR','ask','stuck','ask','ask','run'];const ag=['≥ 3h','2h','2h','≥ 2h','1h','55m','≥ 50m','40m','31m','25m','22m','≥ 18m','15m','12m','9m','7m','5m','3m','2m','1m'];
 for(let i=0;out.length<38;i++){const kd=ks[i%ks.length];const cl=(i%3)!=1;out.push({kind:kd,title:sname(),repo:['api','web','infra'][i%3],age:(cl&&kd!='PR'&&kd!='run'?'':'')+(ag[i%ag.length]),cloud:kd=='PR'||kd=='run'?0:cl?1:0})}return out})();
const queuePane=(num_)=>`<div class="pane" style="flex:2"><div class="pnh row"><span class="pn fn">${num_}</span><span class="b">Queue</span><span class="faint xs">${n('total',75)} waiting · by rank</span><span class="grow"></span><span class="faint xs">cloud 12s</span></div>
 <div class="col" style="flex:1;min-height:0;overflow:hidden">${qrows.map((q,i)=>`<div class="r1 row${i==0?' sel':''}" style="padding-left:10px">${i==0?'':''}<span class="faint xs mono fn" style="width:20px">${i+1}</span>${q.kind=='ask'||q.kind=='stuck'?m(q.kind):kt(q.kind)}<span class="grow nw${i==0?' b':''}">${esc(q.title)}</span><span class="faint xs fn">${q.repo}</span><span class="mono xs faint fn" style="width:20px">${q.cloud?'cl':'lo'}</span><span class="age fn" style="width:44px;text-align:right">${q.age}</span></div>`).join('')}
 <div class="r1 row faint xs" style="padding-left:14px">▸ 37 more waiting</div></div></div>`;
page('51-watch-three-panes-1920',1920,1080,line(F2,'Focus','wide',{onstage:0,next:[Q[0]]})+`<div class="panes">${watchPane(1,{flex:3,rows:22})}${prPane(2,{flex:2,more:diffBlk})}${queuePane(3)}</div>`+watchActs);

// ---------- 43, 55: Sessions lens, 1,760 of 2,000 cloud. Lines per column = floor((H - 32 - 36 - 36) / 24); columns = floor((W - 360) / 330).
const repos2={api:{need:15,stuck:9,mov:74,rev:105,quiet:480,stale:8},web:{need:14,stuck:8,mov:81,rev:100,quiet:495,stale:21},infra:{need:11,stuck:6,mov:55,rev:95,quiet:452,stale:13}};
const sumR=k=>Object.values(repos2).reduce((a,r)=>a+r[k],0);
assert.deepEqual([sumR('need'),sumR('stuck'),sumR('mov'),sumR('rev'),sumR('quiet')],[40,23,210,300,1427]);
const lages=['38s','1m','2m','2m','3m','4m','6m','8m','11m','14m','17m','21m','25m','31m','38m','46m','52m','1h','1h','2h','2h','3h','4h','5h'];
function sessionsLens(o={}){
 const w=1440,h=900,per=Math.floor((h-104)/24),cols=3,L=per*cols,avail=L-18,R=5,mt=avail-3*R,Ms=[22,22,22];assert.equal(Ms.reduce((a,b)=>a+b),mt);
 const names=['Split the router module'];const nm=i=>names[i]||(names[i]=sname());
 const flat=[];let ni=0;const marked=[];
 const fold=t=>`<div class="r1 row faint xs" style="padding-left:14px">▸ ${t}</div>`;
 Object.entries(repos2).forEach(([r,v],ri)=>{
  flat.push(`<div class="sh row" style="border-top:1px solid var(--bd)"><span class="b fn">▾ acme/${r}</span><span class="grow"></span>${[['ask',v.need],['stuck',v.stuck],['mov',v.mov],['rev',v.rev],['quiet',v.quiet]].map(([k,x])=>`<span class="row fn faint xs" style="gap:4px">${m(k)}${x}</span>`).join('')}</div>`);
  flat.push(fold(`${m('ask')} ${v.need} asks · ${m('stuck')} ${v.stuck} stuck — in the queue`));
  for(let i=0;i<Ms[ri];i++){const t=nm(ni++),mk=o.marked&&ri==0&&i<8;if(mk)marked.push(t);flat.push({m:'mov',t,age:lages[i%24],lo:!mk&&(i*5+ri)%8==0&&!(ri==0&&i==0),sel:ri==0&&i==0,mk})}
  flat.push(fold(`${v.mov-Ms[ri]} more moving`));
  for(let i=0;i<R;i++)flat.push({m:'rev',t:nm(ni++),age:['1d','1d','2d','2d','3d'][i],lo:(i+ri)%4==3});
  flat.push(fold(`${v.rev-R} more ready for review`));
  flat.push(fold(`<span class="cb"></span> ${v.stale} stale · quiet 14d or more`));
  flat.push(fold(`${v.quiet-v.stale} more quiet · newest 14m`))});
 const srow=x=>{if(typeof x=='string')return x;return `<div class="r1 row${x.sel||x.mk?' sel':''}" style="padding-left:14px">${o.marked?`<span class="cb${x.mk?' on':''}"></span>`:''}${m(x.m)}<span class="grow nw${x.sel?' b':''}">${esc(x.t)}</span><span class="mono xs faint fn" style="width:18px">${x.lo?'lo':'cl'}</span><span class="age fn" style="width:34px;text-align:right">${x.age}</span></div>`};
 const vis=flat.slice(0,L);assert.equal(vis.length,99);assert.equal(flat.length,99);
 const colsH=Array.from({length:cols},(_,i)=>`<div class="lcol">${vis.slice(i*per,(i+1)*per).map(srow).join('')}</div>`).join('');
 const headTxt=`${n('sessions',2000)} · ${n('cloudn',1760)} cloud (cl) · ${n('localn',240)} local (lo) · ${n('ask',40)} asks · ${n('stuck',23)} stuck · ${n('mov',210)} moving · ${n('rev',300)} review · ${n('quiet',1427)} quiet`;
 const peek=`<div class="peek watched"><div class="row" style="gap:8px">${m('mov')}<span class="ttl nw">Split the router module</span>${cw()}</div><div class="dim sm nw">acme/api · Work · split-router-module · last event 38s ago</div>
 <div class="blk row" style="gap:10px;padding:8px 12px"><span class="ok b fn">Working</span><span class="nw dim sm">running for 41m</span><span class="grow"></span><span class="faint xs nw">cloud checked 12s ago</span></div>
 ${actBlk(ACTW,12,{foot:'Older rows: Enter opens the pane.'})}
 <div class="blk col" style="gap:4px"><div class="row" style="gap:8px"><span class="cap">Checks</span><span class="grow"></span><span class="xs faint">github 41s ago</span></div><div class="sm" data-src="github">3 of 5 passed · <span class="faint">integration tests running · docs check queued</span></div></div>
 ${factsBlk([['State','Working'],['Since','Thu 15:39'],['Last event','Thu 16:19'],['Branch','split-router-module'],['PR','#489 · draft · checks 3 of 5'],['Diff',`${add(299)} ${del(292)} · 4 files`],['Not reported by claude.ai: model, tokens, context, cost','',1]],'',{st:''})}</div>`;
 const keys=[['Enter','open'],['Alt+Enter','open on claude.ai'],['Space','mark'],['a','archive…'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['h l','fold'],['/','filter'],['.','all actions'],[',','menu'],['Esc','back']];
 const right=o.markhead?`${n('marked',8)} marked · cloud 12s ago · age = last event`:`cloud 12s ago · age = last event`;
 return {marked,html:line(F2,'Sessions','mid',{onstage:0,next:[Q[0]]})+`<div class="stage"><div class="lhead row"><span class="t">Sessions</span><span class="dim sm nw">${headTxt}</span><span class="grow"></span><span class="faint xs row hk nw">${right} · ${kbd('v')} layout</span></div>
<div class="lbody">${colsH}${peek}</div>${o.keys||acts(keys)}${o.over||''}</div>`}}
const SL=sessionsLens();
page('43-lens-sessions-mostly-cloud',1440,900,SL.html);
const SL2=sessionsLens({marked:1,keys:acts([['Ctrl+Enter','archive 8'],['Esc','cancel']],'Any other key closes this.')});
const dlg=`<div class="scrim"></div><div class="dlg wide" style="left:380px;top:150px"><div class="t">Archive ${n('marked',8)} sessions in Neil?</div><div class="dim">They keep running on claude.ai. Neil stops showing them.</div>
 <div class="col" style="border:1px solid var(--bd);border-radius:6px;background:var(--panel)">${SL2.marked.map((t,i)=>`<div class="tr row${i?'':' first'}" style="padding:0 12px">${m('mov')}<span class="grow nw">${esc(t)}</span><span class="mono xs faint fn">cl</span><span class="faint xs fn" style="width:70px;text-align:right">acme/api</span></div>`).join('')}</div>
 <div class="row" style="gap:16px;padding-top:4px">${kl('Ctrl+Enter','archive 8')}${kl('Esc','cancel')}<span class="grow"></span><span class="faint xs">Any other key closes this.</span></div></div>`;
assert.equal(SL2.marked.length,8);
page('55-archive-cloud-confirm',1440,900,SL2.html.replace(/<div class="acts row/,dlg+'<div class="acts row'));

// ---------- 44: the nine strip states for watched sessions
const cell=(lab,strip,note)=>`<div class="cell row" style="height:50px"><span class="sm b fn" style="width:190px">${lab}</span><div style="width:800px;flex:none;border:1px solid var(--bd)">${strip}</div><span class="sm dim grow" style="padding-left:14px;white-space:normal">${note}</span></div>`;
const K=k=>`<span class="kt row">${k}</span>`;
page('44-strip-states-cloud',1440,570,`<div class="lhead row"><span class="t">Status strip</span><span class="dim sm nw">26 px under the pane head of every session pane in Focus. Always there. It never shows question text.</span></div>
${cell('watch, idle',`<div class="strip row watched"><span class="nw">cloud 12s ago · github 41s ago · checks every 60s</span><span class="grow"></span>${kbd('r')}<span class="fn">check now</span></div>`,'Source ages only. State and last event are in the state block below it.')}
${cell('watch, quiet too long',`<div class="strip stk row watched">${kt('stuck')}<span class="b nw">Port retry queue</span><span class="nw">running, no event for 2h 10m</span><span class="grow"></span>${kbd('Alt+Enter')}<span class="fn">open on claude.ai</span></div>`,'Yellow. Neil derived it from the age of the last event.')}
${cell('watch, this session asks',`<div class="strip ask row watched">${kt('ask')}<span class="b nw">Rotate auth tokens</span><span class="nw">answer on claude.ai</span><span class="grow"></span>${kbd('Enter')}<span class="fn">open</span>${kbd('Shift+Down')}<span class="fn">snooze</span></div>`,'Red. The pane shows the away card over its side column.')}
${cell('arrival of another item',`<div class="strip ask row watched">${kt('ask')}<span class="b nw">Bump dependencies</span><span class="nw">cloud · ≥ 1d · acme/web</span><span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span>${kbd('Ctrl+Shift+N')}<span class="fn">not now</span></div>`,'Repository goes first when the pane is narrow, then the title is cut.')}
${cell('opened, watch pane',`<div class="strip row watched" style="background:var(--raised);color:var(--fg);border-bottom:2px solid var(--acc)"><span class="b fn acc">opened</span><span class="nw">Bump dependencies on claude.ai · set aside 10 min</span><span class="grow"></span>${kbd('Ctrl+Z')}<span class="fn">put back</span></div>`,'Never “sent” or “delivered”: Neil cannot know.')}
${cell('opened, terminal focus',`<div class="strip row watched" style="background:var(--raised);color:var(--fg);border-bottom:2px solid var(--acc)"><span class="b fn acc">opened</span><span class="nw">Bump dependencies on claude.ai · set aside 10 min</span><span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span></div>`,'Only the reserved Ctrl+Shift chords are drawn there, so no Ctrl+Z.')}
${cell('answered there',`<div class="strip oks row watched"><span class="b fn">moving again</span><span class="nw">Bump dependencies · answered on claude.ai · seen 16:12</span></div>`,'Green. Seen by the next cloud check.')}
${cell('still waits',`<div class="strip ask row watched">${kt('ask')}<span class="b nw">Rotate auth tokens</span><span class="nw">opened 10m ago · still waits · back in the queue</span><span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span></div>`,'The item is back at its rank.')}
${cell('cloud not checked',`<div class="strip stk row watched"><span class="b fn">stale</span><span class="nw">cloud states are 6m old · not signed in</span><span class="grow"></span>${kbd('r')}<span class="fn">check now</span></div>`,'Watch pane. The Line shows the same chip.')}
${cell('no link',`<div class="strip row watched"><span class="nw">found on GitHub only · no claude.ai link · last push 3h</span></div>`,'Plain. No key opens a page.')}`);

// ---------- 46: cloud list down, nothing else known to wait (T8)
const S46={total:0,oldest:null,k:{ask:0,stuck:0,pr:0,run:0,config:0},f:{mov:0,rev:0,quiet:0},opened:0,full:{ask:0,stuck:0}};
const LK={cloud:[0,0,210,300,1250],local:[0,0,20,15,205]};assert.equal(LK.cloud.reduce((a,b)=>a+b),1760);assert.equal(LK.local.reduce((a,b)=>a+b),240);
const lkTop=[['Split the router module','api','38s'],['Refactor audit log','web','2m'],['Cache rate limiter','infra','4m'],['Add email templates','api','6m'],['Tidy session store','web','9m'],['Port metrics exporter','infra','11m']];
const tr46=(lab,row,note,b)=>`<div class="tr row${b?' b':''}" style="height:30px;padding:0 4px"><span class="grow nw">${lab}</span>${row.map(x=>`<span class="mono fn" style="width:70px;text-align:right">${num(x)}</span>`).join('')}<span class="mono fn b" style="width:80px;text-align:right">${num(row.reduce((a,c)=>a+c,0))}</span><span class="faint xs fn" style="width:180px;padding-left:16px">${note}</span></div>`;
const localMov=Array.from({length:20},(_,i)=>[sname(),['api','web','infra'][i%3],['now','12s','31s','1m','3m','4m','7m','9m','14m','20m','25m','31m','38m','46m','52m','1h','1h','2h','2h','3h'][i]]);
page('46-cloud-not-checked',1440,900,line(S46,'Stale','mid',{onstage:0,nofleet:true,stale:true,chip:`stale: cloud 6m`,next:[]})+`<div class="stage"><div class="body"><div class="main" style="padding:22px 28px;gap:16px">
 <div style="font-size:26px;font-weight:700;line-height:1.3;max-width:900px">Nothing known needs you — but ${n('cloudn',1760)} cloud sessions were not checked for 6 min.</div>
 <div class="dec warn col" style="gap:10px;max-width:900px"><div class="row" style="gap:8px"><span class="cap yel">Cloud list down</span><span class="grow"></span><span class="xs faint">last ok 6m ago · 3 tries</span></div><div class="qn">Not signed in: run claude and /login.</div><div class="sm dim" style="max-width:640px;white-space:normal">The helper asked claude.ai three times. Each answer was “not signed in”. Local sessions and GitHub are checked as before.</div>
 <div class="row" style="gap:12px">${kl('o','open the fix')}${kl('r','check now')}<span class="grow"></span><span class="faint xs">retries every 30s</span></div></div>
 ${sec('Last known, 6 min ago',`${n('localn',240)} local sessions checked now`,`<div class="tr row faint xs" style="height:24px;padding:0 4px;border-top:none"><span class="grow">where</span>${['asks','stuck','moving','review','quiet'].map(x=>`<span class="fn" style="width:70px;text-align:right">${x}</span>`).join('')}<span class="fn" style="width:80px;text-align:right">all</span><span class="fn" style="width:180px;padding-left:16px">state</span></div>${tr46('cloud (cl)',LK.cloud,'not checked for 6 min')}${tr46('local (lo)',LK.local,'checked now')}<div class="tr row b" style="height:30px;padding:0 4px"><span class="grow">both</span>${[['ask',0],['stuck',0],['mov',230],['rev',315],['quiet',1455]].map(([k,v])=>`<span class="mono fn" style="width:70px;text-align:right">${n(k,v)}</span>`).join('')}<span class="mono fn b" style="width:80px;text-align:right">${n('sessions',2000)}</span><span class="fn" style="width:180px"></span></div>`,'max-width:900px')}
 ${sec('Cloud sessions moving when last checked','not confirmed',`<div class="tbl">${lkTop.map(([t,r,a],i)=>`<div class="tr row tall${i?'':' first'}">${m('mov')}<span class="grow nw">${esc(t)}</span><span class="faint xs fn">${r} · cloud · ${a}</span></div>`).join('')}</div><div class="foot row"><span>Neil cannot say what they do now.</span></div>`,'max-width:900px')}
 <div class="blk col" style="max-width:900px;gap:4px"><span class="cap">Why there is no all clear</span><div class="sm dim" style="white-space:normal;max-width:620px">Neil does not say that nothing waits while a source is down. The chip in the Line stays until one check passes.</div></div>
 </div><div class="side" style="width:440px;gap:12px">
 ${sec('Still checked',`local now · github 41s ago`,`<div class="hrow row" style="border-top:none"><span class="grow b">GitHub</span><span class="ok xs fn">ok · 0 pull requests, 0 runs wait for you</span></div><div class="hrow row"><span class="grow b">Local sessions</span><span class="ok xs fn">ok · 0 asks, 0 stuck</span></div><div class="hrow row"><span class="grow b">Cloud sessions</span><span class="yel xs fn">not checked · 6 min</span></div>`)}
 ${sec('Local sessions moving','20 of 240 · lo',`<div class="tbl">${localMov.map(([t,r,a],i)=>`<div class="tr row${i?'':' first'}">${m('mov')}<span class="grow nw">${esc(t)}</span><span class="faint xs fn">${r}</span><span class="mono xs faint fn" style="width:18px">lo</span><span class="age fn" style="width:34px;text-align:right">${a}</span></div>`).join('')}</div><div class="foot row"><span>All 20 local sessions that move.</span></div>`)}
 </div></div>${acts([['o','open the fix'],['r','check now'],['.','all actions'],[',','menu']],'Nothing here is a claim about cloud sessions.')}</div>`);

// ---------- 45, 47, 54, 56: hosted ask / opened states
const aside45=[['Rotate auth tokens','still waits · checked 12s ago'],['Bump dependencies','moving again','ok']];
page('45-after-hand-off',1440,900,hostedTriage(S45,P(S45,1),{next:[Q[3]],up:[Q[3],Q[4],Q[5]],aside:aside45,why:'here because: oldest ask here (1d)',over:`<div class="notice row" style="width:500px;gap:10px"><span class="acc b fn">opened</span><span class="nw grow">Bump dependencies on claude.ai · set aside 10 min</span>${kl('Ctrl+Z','put back')}</div>`}));
page('47-opened-still-waits',1440,900,triageCloud(S47,T1,P(S47,1),'mid',{attach:1,rows:17,note:'opened 10m ago · still waits',up:[Q[2],Q[3]],aside:[['Bump dependencies','still waits · checked 12s ago · back at 16:31']],
 act:[['Thu 16:20','neil','you opened it on claude.ai 10m ago · no change since'],...ACT1.slice(0,0),...ACT1],line:{next:[Q[2]]}}));
assert.equal(F2.total-S54.total,48);
page('54-filter-here',1440,900,hostedTriage(S54,P(S54,1),{mode:'Filtered',chip:`filter: here · ${n('hidden',48)} away hidden`,next:[Q[4]],up:[Q[4],Q[5],Q[8]],why:'here because: oldest ask here (1d)'}));
page('56-snooze-then-answer',1440,900,hostedTriage(S56,P(S56,2),{sel:0,next:[Q[3]],up:[Q[3],Q[4],Q[5]],over:`<div class="notice row" style="width:520px;gap:10px"><span class="ok b fn">snoozed</span><span class="nw grow">Bump dependencies · 1h</span>${kl('Ctrl+Z','take back')}</div>`}));

// ---------- 49: watched, stuck (failed on claude.ai)
const ACT6=[['Thu 16:19','neil','cloud check: still failed'],['Wed 19:24','github','pull request #93 stays draft; branch is 1 commit behind'],['Wed 19:22','github','check unit tests (ubuntu) failed · 2m 08s'],['Wed 19:21','github','check lint failed · 14s'],['Wed 19:20','cloud','state changed: working → failed'],['Wed 19:20','cloud','push rejected: non-fast-forward on claude/port-retry-queue'],['Wed 19:17','cloud','ran cargo test -p web retry: 3 failed'],['Wed 19:09','cloud','edited src/retry/backoff.rs and 2 more files'],['Wed 18:58','github','push 6a0e4b3 “Shared backoff helper” to claude/port-retry-queue'],['Wed 18:51','cloud','ran cargo test -p web retry: 41 passed'],['Wed 18:44','cloud','edited src/retry/queue.rs'],['Wed 18:30','github','pull request #93 opened as draft'],['Wed 18:22','cloud','wrote the plan: 5 steps'],['Wed 18:20','cloud','started on claude/port-retry-queue'],['Wed 18:20','neil','first seen by Neil'],['Wed 18:12','github','branch claude/port-retry-queue created'],['Wed 18:11','cloud','session created from claude.ai'],['Wed 18:11','neil','not seen before this'],['Wed 16:40','github','pull request #90 merged to main'],['Wed 15:02','github','push 77d1a9e “Update lockfile” to main'],['Wed 13:35','github','check docs check passed on main · 9s'],['Wed 11:10','github','push 3e4f5a6 “Fix typo in CI docs” to main']];
const T6={title:'Port retry queue',repo:'acme/web',profile:'Work',pr:'#93',D:{ACT:ACT6,CHK:[['failed','lint','14s · Wed 19:21'],['passed','build','52s · Wed 19:22'],['failed','unit tests (ubuntu)','2m 08s · Wed 19:22'],['failed','integration tests','1m 40s · Wed 19:23'],['passed','docs check','9s · Wed 19:22']],COM:[['6a0e4b3','Shared backoff helper','Wed 18:58'],['d91c5e2','Retry queue: use backoff','Wed 18:44'],['2b7f0a8','Plan: retry queue steps','Wed 18:22'],['f3a6c10','Add retry module','Wed 18:20'],['8e1d2b5','Init branch','Wed 18:12']],CH:[['src/retry/backoff.rs',72,0],['src/retry/queue.rs',44,31],['src/retry/mod.rs',9,2],['tests/retry/backoff.rs',58,0],['Cargo.toml',2,1],['src/retry/config.rs',12,0],['tests/retry/queue.rs',31,4],['docs/retry.md',9,0]],NF:8,
 FACTS:[['State','Failed'],['Since','Wed 19:20 · ≥ 21h'],['Last event','Wed 19:24 · 21h ago'],['Branch','claude/port-retry-queue'],['PR','#93 · draft · 1 commit behind'],['Checks','2 of 5 passed · 3 failed'],['Diff',`${add(185)} ${del(34)} · 8 files`],['Origin','claude.ai · acme/web · Work'],['Not reported by claude.ai: model, tokens, context, cost','',1]],
 REC:['Moved the retry queue to a shared backoff helper. Two of five plan steps are done and the helper has its own tests.','The last push was rejected. Three checks on the pull request fail: lint, unit tests and integration tests.'],MSG:null}};
page('49-watched-stuck',1440,900,triageCloud(F2,T6,'7 of 75','mid',{stuck:1,why:'here because: failed on claude.ai, stuck ≥ 21h',rows:22,up:[Q[7],Q[8],Q[9]],line:{next:[Q[7]]}}));

// ---------- 48: GitHub only, no claude.ai link
const ACTG=[['Thu 13:12','github','push c81d3a2 “Trim export batch size” to export-job-trim'],['Thu 13:12','github','check lint passed · 12s'],['Thu 13:13','github','check unit tests failed · 1m 51s'],['Thu 11:40','github','push 5fe20b9 “Stream rows, do not buffer” to export-job-trim'],['Thu 11:41','github','check lint passed · 11s'],['Thu 11:44','github','check unit tests passed · 1m 49s'],['Thu 10:05','github','pull request #487 opened as draft'],['Thu 09:58','github','push 0b3c7d4 “Measure export memory” to export-job-trim'],['Thu 09:50','github','branch export-job-trim created'],['Wed 17:30','github','pull request #483 merged to main'],['Wed 15:12','github','push 4d8e91a “Pin the csv crate” to main'],['Wed 12:40','github','check docs check passed on main · 9s']].sort((a,b)=>0);
const ACTG2=[['Thu 16:20','neil','looked for a claude.ai link: none found'],['Thu 13:13','github','check unit tests failed · 1m 51s'],['Thu 13:12','github','check lint passed · 12s'],['Thu 13:12','github','push c81d3a2 “Trim export batch size” to export-job-trim'],['Thu 11:44','github','check unit tests passed · 1m 49s'],['Thu 11:41','github','check lint passed · 11s'],['Thu 11:40','github','push 5fe20b9 “Stream rows, do not buffer” to export-job-trim'],['Thu 10:05','github','pull request #487 opened as draft'],['Thu 09:58','github','push 0b3c7d4 “Measure export memory” to export-job-trim'],['Thu 09:50','github','branch export-job-trim created'],['Thu 09:50','neil','first seen by Neil'],['Wed 17:30','github','pull request #483 merged to main'],['Wed 15:12','github','push 4d8e91a “Pin the csv crate” to main'],['Wed 12:40','github','check docs check passed on main · 9s'],['Wed 11:02','github','push 91c0d3f “Bump csv to 1.3” to main'],['Wed 10:15','github','check lint passed on main · 12s'],['Tue 16:20','github','push 3b9a7e1 “Add export benchmark” to main'],['Tue 14:05','github','check docs check passed on main · 9s'],['Tue 11:30','github','pull request #480 merged to main'],['Tue 10:12','github','push 6d4f0c2 “Tidy CSV headers” to main'],['Mon 17:45','github','check lint passed on main · 12s'],['Mon 15:03','github','push 0e7c1b8 “Bump serde to 1.0.215” to main']];
const CHKG=[['passed','lint','12s · Thu 13:12'],['passed','build','49s · Thu 13:13'],['failed','unit tests','1m 51s · Thu 13:13'],['passed','integration tests','2m 12s · Thu 13:15'],['passed','docs check','9s · Thu 13:14']];
const COMG=[['c81d3a2','Trim export batch size','Thu 13:12'],['5fe20b9','Stream rows, do not buffer','Thu 11:40'],['0b3c7d4','Measure export memory','Thu 09:58'],['7a1e6c8','Init branch','Thu 09:50'],['2e8b4f6','Plan: export trim','Thu 09:52']];
const ghCard=`<div class="dec col" style="gap:10px;padding:14px 16px;background:var(--raised);border-color:var(--ctl)"><div class="row" style="gap:8px">${m('quiet')}<span class="cap">No claude.ai link</span><span class="grow"></span><span class="xs faint nw">last push 3h ago</span></div>
 <div class="qn" style="font-size:19px">Neil found this session on GitHub only. It has no claude.ai link.</div><div class="sm dim">Neil can show its pushes and its pull request. Whether it works, waits or has stopped is not known.</div>
 <div class="abtn2 row" style="height:40px">${kbd('Shift+O')}<span class="b">Show the pull request beside</span></div>
 <div class="sm dim" style="white-space:normal">Nothing here can open a page for this session, so there is no key for it.</div></div>`;
const o48={rows:22};
const CHG=[['src/export/batch.rs',22,31],['src/export/stream.rs',64,18],['tests/export/memory.rs',41,0],['Cargo.toml',1,1],['src/export/mod.rs',8,2],['docs/export.md',6,0]];
page('48-no-link',1440,900,line(F2,'Triage','mid',{onstage:0,next:[Q[0]]})+`<div class="stage"><div class="watched col" style="flex:1;min-height:0"><div class="phead row">${m('quiet')}<span class="ttl fn">Trim export job</span>${cw('GITHUB ONLY','gh')}<span class="dim sm nw">acme/api · Work · PR #487</span><span class="grow"></span><span class="faint xs fn">opened from the Sessions lens</span></div>
 <div class="body"><div class="main" style="gap:12px"><div class="row" style="gap:12px;align-items:stretch;flex:1;min-height:0"><div class="col grow" style="gap:12px;min-height:0">${recapBlk(['A branch with 3 pushes and an open draft pull request. Its last push changed the export batch size.','No state is reported for it: it may work, wait or be finished.'],'github · Thu 13:12')}
 ${actBlk(ACTG2,o48.rows,{st:'flex:1;min-width:0;min-height:0;overflow:hidden'})}</div><div class="col" style="width:400px;flex:none;gap:12px;min-height:0">${chgBlk(CHG,6,'',34)}${chkBlk(CHKG)}${comBlk(COMG)}</div></div></div>
 <div class="side" style="width:440px">${factsBlk([['State','Unknown','','neil'],['Last push','Thu 13:12 · 3h ago'],['Branch','export-job-trim','','github'],['PR','#487 · draft · review not asked'],['Checks','4 of 5 passed · 1 failed'],['Diff',`${add(128)} ${del(50)} · 6 files`],['Origin','GitHub only · acme/api · Work','','github'],['Not reported: state, model, tokens, context, cost','',1,'neil']])}${upnext([Q[0],Q[1],Q[2]],{two:1})}<div class="grow"></div>${ghCard}</div></div></div>${acts([['Shift+O','PR beside'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['a','archive…'],['.','all actions'],[',','menu']])}</div>`);

// ---------- 50: a hosted terminal pane, with the short pane for a cloud arrival over its top rows
const T2={title:'Bump dependencies',repo:'acme/web',q:'Run npm audit fix?',read:'Wed 21:40',wait:'1d'};
const sh=[['f','~/acme/api  split-router-module'],['u','$ cargo test -p api router'],['f','   Compiling api v0.14.2 (/home/dev/acme/api)'],['f','    Finished test profile in 6.2s'],['f','running 44 tests'],['f','test router::read::tests::lists_with_cursor ... ok'],['f','test router::read::tests::search_paginates ... ok'],['f','test router::write::tests::create_returns_201 ... ok'],['f','test router::write::tests::rejects_stale_etag ... ok'],['f','test router::nested::mounts_under_prefix ... ok'],['f','test result: ok. 44 passed; 0 failed; finished in 1.84s'],['f',''],['u','$ git status -sb'],['f','## split-router-module...origin/split-router-module [ahead 2]'],['f',' M src/router/read.rs'],['f',' M tests/router/fixtures.rs'],['f',''],['u','$ git diff --stat'],['f',' src/router/read.rs      |  4 +++-'],['f',' tests/router/fixtures.rs | 12 ++++++------'],['f',' 2 files changed, 9 insertions(+), 7 deletions(-)'],['f',''],['u','$ cargo clippy -p api -- -D warnings'],['f','    Checking api v0.14.2 (/home/dev/acme/api)'],['f','    Finished dev profile in 3.1s'],['f',''],['u','$ git log --oneline -5'],['f','4d7c0e9 Split read and write routers'],['f','b2e19a0 Add router fixtures'],['f','91c2d3f Move mount helpers'],['f','7a0b6e4 Plan: split router'],['f','e05f7b2 Init branch']];
const prompt=t=>`<div class="row tl u" style="gap:0">$ ${esc(t)}<div class="cur"></div></div>`;
const shortPane=`<div class="inset watched" style="top:80px;border-bottom:2px solid var(--acc)"><div class="pnh row" style="background:var(--bg)">${kt('ask')}<span class="b nw">Bump dependencies</span>${cw()}<span class="faint xs nw">acme/web · ≥ 1d · short pane over the top rows</span><span class="grow"></span></div>
 <div class="row" style="align-items:stretch;gap:12px;padding:10px 12px"><div style="width:470px;flex:none" class="col">${awayCard(T2,{attach:0,noline:1})}</div>${actBlk([['Thu 16:20','neil','cloud check: still waiting for you'],['Wed 21:40','cloud','state changed: working → waiting for you'],['Wed 21:39','github','check build passed · 51s'],['Wed 21:36','cloud','ran npm audit: 2 moderate advisories']],4,{st:'flex:1;min-width:0'})}</div>
 <div class="acts row" style="padding:0 12px;gap:14px">${kl('Enter','open on claude.ai')}${kl('Ctrl+Shift+L','full pane')}${kl('Esc','back')}</div></div>`;
const files88=[['package.json',14,14],['package-lock.json',412,388],['CHANGELOG.md',6,0]];
const chk88=[['passed','lint','11s'],['passed','build','51s'],['passed','unit tests','1m 12s'],['passed','docs check','9s']];
page('50-short-pane-cloud-arrival',1440,900,line(F2,'Visit','mid',{onstage:0,next:[Q[0]]})+`<div class="panes"><div class="pane foc" style="flex:3"><div class="pnh row"><span class="pn fn">1</span>${m('mov')}<span class="b nw">Split the router module</span><span class="faint xs nw">terminal · local</span></div>
 <div class="tabs row"><span class="tab row">agent</span><span class="tab on row">zsh 1</span><span class="tab row">zsh 2</span><span class="tab row">history</span></div>
 <div class="strip ask row">${kt('ask')}<span class="b nw">Bump dependencies</span><span class="nw">cloud · open below · the terminal keeps running</span><span class="grow"></span>${kbd('Esc')}<span class="fn">back to the terminal</span></div>
 <div class="term col" style="flex:1;min-height:0;padding:8px 12px;justify-content:flex-end">${tl(sh)}${prompt('git commit -am "Fix fixture imports"')}</div>${shortPane}
 <div class="acts row" style="padding:0 10px;gap:12px">${kl('Ctrl+Shift+T','leave terminal')}${kl('Ctrl+Shift+Space','menu')}${kl('Ctrl+Shift+C','copy')}</div></div>
 ${prPane(2,{flex:2,title:'Bump dependencies',id:'#88',head:'Checks passed: 4 of 4',desc:'Updates 14 packages to their latest minor versions. All 318 tests pass. Two moderate advisories remain.',chk:chk88,files:files88,more:diffBox('package.json',[['f','@@ package.json  14 added, 14 removed'],['d','-    "axum": "0.7.4",'],['u','+    "axum": "0.7.9",'],['d','-    "tokio": "1.36.0",'],['u','+    "tokio": "1.41.1",'],['d','-    "serde": "1.0.197",'],['u','+    "serde": "1.0.215",'],['d','-    "tower": "0.4.13",'],['u','+    "tower": "0.5.1",'],['f','']])+`<div class="blk col"><span class="cap">Advisories</span><div class="sm dim">2 moderate. The fix changes the lockfile for 6 packages.</div></div>`})}</div>`);

// ---------- 52, 53: narrow and compact
page('52-triage-cloud-1024',1024,768,triageCloud(F2,T1,P(F2,1),'narrow',{attach:1,rows:12,line:{}}));
page('53-triage-cloud-compact-760',760,800,triageCloud(F2,T1,P(F2,1),'compact',{attach:1,rows:9,line:{w:760}}));
// ---------- round 7: 57 zoom 200 %, 58 watch pane at zoom 200 %, 59 away card locked, 60 run locally
page('57-triage-cloud-zoom200',720,450,triageCloud(F2,T1,P(F2,1),'compact',{attach:1,nomsg:1,rows:3,tight:1,line:{w:720}}),{zoom:2});
const chkSum=rows=>{const c=s=>rows.filter(r=>r[0]==s).length;return sec('Checks','github 41s ago',`<div class="tbl"><div class="tr row first" data-src="github"><span class="grow sm nw">${c('passed')} passed · ${c('running')} running · ${c('queued')} queued</span>${kbd('PgDn')}<span class="faint xs fn">by name</span></div></div>`)};
const watchStack=()=>`<div class="pane foc watched" style="flex:1"><div class="pnh row"><span class="pn fn">1</span>${m('mov')}<span class="b nw">Split the router module</span>${cw()}<span class="faint xs nw">acme/api · Work</span></div>
 <div class="strip row"><span class="nw">cloud 12s ago · github 41s ago · checks every 60s</span><span class="grow"></span>${kbd('r')}<span class="fn">check now</span></div>
 <div class="stblock row" style="height:44px;padding:0 12px;gap:10px">${m('mov')}<span class="state ok fn">Working</span><span class="dim nw sm">running for 41m · since Thu 15:39 · last event 38s ago</span></div>
 <div class="col" style="flex:1;min-height:0;overflow:hidden;padding:8px 12px;gap:8px">${actBlk(ACTW,4,{st:'flex:none'})}${chkSum(chk3)}</div></div>`;
page('58-watch-pane-zoom200',720,450,line(F2,'Focus','compact',{onstage:0,w:720})+`<div class="panes">${watchStack()}</div>`+acts([['Alt+Enter','open on claude.ai'],['r','check now'],['Down','next'],['.','all actions (+6)'],[',','menu']],'','padding:0 12px;gap:10px'),{zoom:2});
page('59-away-card-lock',1440,900,triageCloud(F2,T1,P(F2,1),'mid',{attach:1,lock:'x',rows:16,up:[Q[1],Q[2]],line:{next:[Q[1]]}}));
const confirmShell=()=>`<div class="scrim"></div><div class="dlg" style="left:400px;top:270px;width:640px"><div class="t">Open a shell in ~/src/acme/api with this command pasted, not run?</div>
 <div class="mono sm" style="padding:8px 10px;border:1px solid var(--ctl);border-radius:5px;background:var(--bg)">cargo test -p api auth::dual_read -- --nocapture</div>
 <div class="sm dim wrap">The shell opens beside this pane with the command typed on its prompt. You press Enter there yourself.</div>
 <div class="row" style="gap:14px">${kl('Ctrl+Enter','open')}${kl('Esc','cancel')}</div><div class="faint xs wrap">Any other key closes this.</div></div>`;
page('60-run-locally-confirm',1440,900,triageCloud(F2,T1,P(F2,1),'mid',{run:1,rows:16,line:{next:[Q[1]]},over:confirmShell()}));
// ---------- 62 (round 8, H4): marks set in a lens. Shift+Down and Shift+Up extend the marks; snooze, pin and mute are one list behind `.`. No Shift+Right.
const SL3=sessionsLens({marked:1,markhead:1,keys:acts([['Space','mark'],[['Shift+Down','Shift+Up'],'extend'],['a','archive…'],['.',`snooze, pin, mute ${n('marked',8)}…`],['Esc','clear marks'],[',','menu']])});
assert.equal(SL3.marked.length,8);
page('62-lens-marks-extend',1440,900,SL3.html);
// ===PAGES===

// ===RUNNER===
// Checks that fail the build (render.cjs): text under 11 px; a bar that overflows; a prose line over 110 characters; a fixed-width cell narrower than its text;
// every count (regCheck); "1 asks"; the words live / tail / terminal inside a .watched container; an answer or terminal key cap (y n i t f b g x o Shift+X) inside a
// .watched container (the run-locally card is the one exception: its keys belong to Neil, not to the watched session); key caps z m p anywhere;
// every Changed / Commits / Checks / Facts / Activity block inside a .watched container carries a source age (" ago") in its head.
require('./render.cjs')({D,pages,COUNTS,statsFile:'stats-cloud.md',countsFile:'counts-cloud.md',countKeys:['total','ask','here','stuck','pr','run','config','opened','mov','rev','quiet','sessions','cloudn','localn','onstage','shown','rest','hidden','other']});
