// Redesign round 6, cloud pages 40-56 (F2: 2,000 sessions, 1,760 cloud + 240 local). node build-cloud.cjs [name-part]
// -> NN-name.html, NN-name.png (Chrome, dark), blitz/NN-name.png, blitz-light/40-*.png, stats-cloud.md, counts-cloud.md. NO_BLITZ=1 skips Blitz.
// Demo data only (invented repos, invented people). Every printed count goes through n(); the build fails when two disagree.
// Own file: does not require the other build. Tokens come from round5/tokens.cjs.
const fs=require('fs'),path=require('path'),assert=require('assert');const D=__dirname;
const {css}=require('../round5/tokens.cjs');
const esc=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const m=c=>`<div class="m ${c}"></div>`,kbd=k=>`<kbd>${esc(k)}</kbd>`;
const kl=(k,l,off)=>`<span class="kl row${off?' off':''}">${kbd(k)}${l?`<span>${l}</span>`:''}</span>`;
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
const S45={...F2,total:73,k:{...F2.k,ask:38},opened:2,full:{ask:38,stuck:23}};
const S47={...F2,total:74,k:{...F2.k,ask:39},opened:1,full:{ask:39,stuck:23}};
const S54={...F2,total:27,k:{ask:10,here:10,stuck:5,pr:9,run:2,config:1},full:{ask:40,stuck:23}};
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
 const kinds=compact?c('ask',k.ask,m('ask'),askW)+c('stuck',k.stuck,m('stuck'),' stuck')+`<span class="cnt row fn"><b>+${n('other',other)}</b> other</span>`
  :c('ask',k.ask,m('ask'),askW)+c('stuck',k.stuck,m('stuck'),' stuck')+c('pr',k.pr,kt('PR'))+c('run',k.run,kt('run'))+c('config',k.config,kt('config'));
 const opened=S.opened>0?c('opened',S.opened,kt('opened')):'';
 const fleet=(compact||narrow||o.nofleet)?'':`<div class="sep"></div>`+c('mov',f.mov,m('mov'),wide?' moving':'')+c('rev',f.rev,m('rev'),wide?' review':'')+c('quiet',f.quiet,m('quiet'),wide?' quiet':'');
 const src=o.stale?'':`<span class="cnt row fn">cloud ${S.cloud||'12s'}</span>`;
 const nn=wide||mid?1:0,nx=nn?(o.next||[]).slice(0,nn):[];
 n('onstage',o.onstage);
 const nextH=nx.length?(()=>{n('shown',nx.length);const q=nx[0];n('rest',S.total-o.onstage-nx.length);return `<div class="sep"></div><span class="row grow nw" style="gap:8px"><span class="faint">next</span>${kt(q.kind)}<span class="dim">${esc(q.title)}${wide?' · '+q.repo:''}${q.cloud?' · cloud':''} · ${q.age}</span><span class="faint">›</span><span class="faint">+${num(S.total-o.onstage-nx.length)}</span></span>`})():'<span class="grow"></span>';
 const usage=wide?`<div class="pill row fn">5h <b>62%</b> <span class="faint">·</span> 7d <b>31%</b></div>`:'';
 return `<div class="line row" style="gap:${wide?12:10}px"><span class="neilbtn row fn">Neil <span class="xs">▾</span></span><span class="mode row">${mode}</span><div class="sep"></div>${tot}${kinds}${opened}${fleet}<div class="sep"></div>${src}${nextH}${usage}</div>`}
const acts=(arr,note='',st='')=>`<div class="acts row" style="${st}">${arr.map(a=>kl(...a)).join('')}<span class="grow"></span>${note?`<span class="faint xs nw">${note}</span>`:''}</div>`;
const notice=h=>`<div class="notice row">${h}</div>`;
const sec=(cap,right,inner,st='')=>`<div class="blk col" style="gap:2px;padding-bottom:4px;${st}"><div class="row" style="height:22px;gap:8px"><span class="cap">${cap}</span><span class="grow"></span><span class="xs faint nw">${right||''}</span></div>${inner}</div>`;
const kvs=rows=>`<div class="tbl">${rows.map(([k,v,dim],i)=>`<div class="hrow row${i?'':' first'}${dim?' faint':''}" style="${i?'':'border-top:none'}">${dim?`<span class="grow nw">${k}</span>`:`<span class="k fn" style="width:78px;color:var(--faint)">${k}</span><span class="grow nw">${v}</span>`}</div>`).join('')}</div>`;
const add=x=>`<span class="add">+${x}</span>`,del=x=>`<span class="del">−${x}</span>`;

// ---------- watched-object blocks
const actRow=([t,s,x],i)=>`<div class="tr row${i?'':' first'}"><span class="mono xs faint fn" style="width:88px">${t}</span><span class="atag ${s} row">${s}</span><span class="grow nw">${x}</span></div>`;
const actBlk=(rows,nr,o={})=>sec('Activity',o.head||'cloud 12s ago · github 41s ago',`<div class="tbl">${rows.slice(0,nr).map(actRow).join('')}</div><div class="foot row"><span>${o.foot||'Start of what Neil has seen.'}</span><span class="grow"></span>${kbd('/')}<span>find</span>${kbd('PgDn')}<span>page</span></div>`,o.st||'');
const chkRow=([s,nm,t],i)=>`<div class="tr row tall${i?'':' first'}"><span class="${s=='passed'?'ok':s=='failed'?'red':'faint'} xs fn" style="width:50px">${s}</span><span class="grow sm nw">${nm}</span><span class="faint xs mono fn">${t}</span></div>`;
const chkBlk=(rows,head)=>sec('Checks',head||'github 41s ago',`<div class="tbl">${rows.map(chkRow).join('')}</div>`);
const comBlk=(rows)=>sec('Commits',`newest ${rows.length}`,`<div class="tbl">${rows.map(([sha,msg,t],i)=>`<div class="tr row tall${i?'':' first'}"><span class="mono xs dim fn" style="width:58px">${sha}</span><span class="grow sm nw">${msg}</span><span class="faint xs fn">${t}</span></div>`).join('')}</div>`);
const chgBlk=(rows,nall,st='',tall)=>sec('Changed',`top ${rows.length} of ${nall} · ${kbd('Shift+O')} PR beside`,`<div class="tbl">${rows.map(([p,a,d],i)=>`<div class="tr row${tall?' tall':''}${i?'':' first'}"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono" style="width:40px;text-align:right">+${a}</span><span class="del xs mono" style="width:40px;text-align:right">−${d}</span></div>`).join('')}</div>`,st);
const recapBlk=(paras,src,st='')=>sec('What it did',src,paras.map((t,i)=>`<div class="prose${i?' dim':''}" style="max-width:none;padding:1px 0">${t}</div>`).join(''),st);
const lastBlk=(txt,read)=>{assert(txt.length<=500,'last message > 500 chars: '+txt.length);return sec('Its last message',`read ${read} · the rest is on claude.ai`,`<div class="msg" style="padding:2px 0 4px">${esc(txt)}</div>`)};
const factsBlk=(rows,head,o={})=>`<div class="blk col" style="gap:0;padding:8px 14px 2px;${o.st||''}"><div class="row" style="height:22px;gap:8px"><span class="cap">Facts</span><span class="grow"></span><span class="xs faint nw">${head||'cloud 12s ago · github 41s ago'}</span></div>${kvs(rows)}</div>`;
const upnext=(items,o={})=>`<div class="blk col" style="gap:0;padding:8px 14px 4px"><div class="row" style="height:22px"><span class="cap">Up next</span><span class="grow"></span><span class="xs faint">read only · yields first</span></div>${items.map((q,i)=>`<div class="hrow row" style="${i?'':'border-top:none'};${o.two?'height:40px':''}">${kt(q.kind)}<span class="grow ${o.two?'col':'nw'}" style="${o.two?'gap:1px':''}"><span class="nw">${esc(q.title)}</span>${o.two?`<span class="faint xs nw">${q.repo} · ${q.cloud?'cloud':'here'} · ${q.age}</span>`:''}</span>${o.two?'':`<span class="faint xs fn">${q.repo} · ${q.cloud?'cloud':'here'} · ${q.age}</span>`}</div>`).join('')}</div>`;
const asideBlk=rows=>`<div class="blk col" style="gap:0;padding:8px 14px 4px"><div class="row" style="height:22px"><span class="cap">Set aside</span><span class="grow"></span><span class="xs faint">opened on claude.ai</span></div>${rows.map(([t,s,cl],i)=>`<div class="hrow row" style="${i?'':'border-top:none'}"><span class="grow nw b">${esc(t)}</span><span class="xs fn ${cl||'faint'}">${s}</span></div>`).join('')}</div>`;

// the away card: the strongest thing on the page
function awayCard(d,o={}){
 const unk=!d.q;
 const q=unk?'It waits for you. Neil could not read what it asks.':esc(d.q);
 const sub=unk?'claude.ai reported the state but not the question. The question is on claude.ai.':`From its last message, read ${d.read}. The options are on claude.ai.`;
 return `<div class="dec away col" style="gap:10px;padding:14px 16px"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Answer on claude.ai</span><span class="grow"></span><span class="xs faint nw">${o.opened?'opened 10m ago · ':''}waiting ≥ ${d.wait||'2d'}</span></div>
 <div class="qn" style="font-size:${unk?17:19}px">${q}</div><div class="sm dim">${sub}</div>
 <div class="abtn row">${kbd('Enter')}<span class="grow nw">Open on claude.ai and answer there</span></div>
 ${o.attach?`<div class="abtn2 row">${kbd('Shift+D')}<span>Attach here…</span><span class="mono faint xs">claude --cloud</span></div>`:`<div class="sm faint">Attach here is not available for this login.</div>`}
 <div class="sm dim" style="white-space:normal">Neil cannot send to this session. Opening sets it aside for 10 min; it comes back if it still waits.</div></div>`}

// ---------- demo content: Rotate auth tokens (cloud ask, known text)
const T1={title:'Rotate auth tokens',repo:'acme/api',profile:'Work',pr:'#482',q:'Drop the legacy token table?',read:'Tue 14:03',wait:'2d'};
const REC1=['Moved token issuance to the new <span class="mono sm">tokens_v2</span> table and added a dual-read path, so old tokens keep verifying while new ones are written in one place.','It stopped before the cleanup step because dropping the old table cannot be undone from the branch.'];
const MSG1='Every active token now reads from tokens_v2. The legacy table is only touched by the dual-read fallback and has had no writes for 14 minutes. Dropping it is the last step of the plan, and it cannot be undone from the branch. Before I do that, should I drop the legacy token table now, or keep it for one more release and add the drop to the follow-up migration? The options and the diff are on claude.ai.';
const ACT1=[['Thu 16:19','neil','cloud check: still waiting for you'],['Thu 08:41','github','mira-k commented on #482: “Fine by me once the legacy table goes.”'],['Wed 10:15','github','review requested from mira-k on #482'],['Tue 14:03','cloud','state changed: working → waiting for you'],['Tue 14:02','github','check docs check passed · 9s'],['Tue 14:01','github','check integration tests passed · 2m 04s'],['Tue 13:58','github','check unit tests passed · 1m 31s'],['Tue 13:52','github','check build passed · 48s'],['Tue 13:51','github','check lint passed · 12s'],['Tue 13:49','github','push a3f91c2 “Dual-read verify, backfill job”'],['Tue 13:31','cloud','edited src/auth/verify.rs and 3 more files'],['Tue 13:22','cloud','ran cargo test -p auth: 61 passed'],['Tue 13:12','github','pull request #482 opened as draft'],['Tue 12:58','cloud','edited migrations/0042_tokens_v2.sql'],['Tue 12:40','cloud','started on claude/rotate-auth-tokens'],['Tue 12:40','neil','first seen by Neil']];
const CHK1=[['passed','lint','12s · Tue 13:51'],['passed','build','48s · Tue 13:52'],['passed','unit tests','1m 31s · Tue 13:58'],['passed','integration tests','2m 04s · Tue 14:01'],['passed','docs check','9s · Tue 14:02']];
const COM1=[['a3f91c2','Dual-read verify, backfill job','Tue 13:49'],['5be07d1','Issue tokens from tokens_v2','Tue 13:31'],['91c4a08','Add backfill for tokens_v2','Tue 13:12'],['0d2e6f3','Create tokens_v2 table','Tue 12:58'],['c7a1b94','Plan: token rotation steps','Tue 12:44']];
const CH1=[['src/auth/issue.rs',64,21],['src/auth/verify.rs',48,17],['migrations/0043_backfill_tokens.sql',92,0],['tests/auth/dual_read.rs',131,4],['migrations/0042_tokens_v2.sql',38,0]];
const FACTS1=[['State','Waiting for you'],['Since','Tue 14:03 · ≥ 2d'],['Last event','Tue 14:03 · 2d ago'],['Branch','claude/rotate-auth-tokens'],['PR','#482 · draft · review not asked'],['Checks','5 of 5 passed'],['Diff',`${add(612)} ${del(238)} · 14 files`],['Origin','claude.ai · acme/api · Work'],['Not reported by claude.ai: model, tokens, context, cost','',1]];
// Dark mode (cloud ask, text unknown)
const T4={title:'Dark mode',repo:'acme/web',profile:'Work',pr:'#91',q:null,wait:'19h'};
const REC4=['Added a dark token set and a theme provider that follows the system setting. Cards, tables and nav are done.','Charts still use hard coded greys, which fail contrast on the dark background.'];
const ACT4=[['Thu 16:19','neil','cloud check: still waiting for you'],['Thu 15:20','github','review requested from ravi-t on #91'],['Thu 14:30','github','mira-k commented on #91: “Charts need a palette decision.”'],['Thu 14:12','github','check visual diff failed · 3m 40s'],['Thu 14:07','github','push 7e2b9c4 “Chart tokens, first pass” to claude/dark-mode'],['Thu 13:52','github','check unit tests passed · 1m 12s'],['Thu 13:41','github','check lint passed · 11s'],['Wed 21:30','neil','cloud check: waiting for you, seen for the first time'],['Wed 21:20','cloud','state changed: working → waiting for you'],['Wed 21:18','cloud','edited src/charts/theme.ts and 2 more files'],['Wed 20:55','github','push 3c1d8aa “Theme provider, nav, tables” to claude/dark-mode'],['Wed 20:31','cloud','ran npm test: 318 passed'],['Wed 19:48','github','pull request #91 opened as draft'],['Wed 19:20','cloud','edited src/theme/tokens.css'],['Wed 19:05','cloud','ran npm run lint: clean'],['Wed 19:02','cloud','read src/charts/ (11 files)'],['Wed 19:00','cloud','wrote the plan: 5 steps'],['Wed 18:57','cloud','started on claude/dark-mode'],['Wed 18:57','neil','first seen by Neil'],['Wed 18:50','github','branch claude/dark-mode created'],['Wed 18:49','cloud','session created from claude.ai'],['Wed 18:49','neil','not seen before this']];
const CHK4=[['passed','lint','11s · Thu 13:41'],['passed','build','52s · Thu 13:43'],['passed','unit tests','1m 12s · Thu 13:52'],['failed','visual diff','3m 40s · Thu 14:12']];
const COM4=[['7e2b9c4','Chart tokens, first pass','Thu 14:07'],['3c1d8aa','Theme provider, nav, tables','Wed 20:55'],['b4f20e7','Dark token set','Wed 19:20'],['1a9d3c6','Plan: dark mode steps','Wed 18:59'],['e05f7b2','Init branch','Wed 18:50']];
const CH4=[['src/charts/theme.ts',86,12],['src/theme/tokens.css',64,3],['src/theme/provider.tsx',41,0],['src/nav/Nav.tsx',18,9],['tests/theme.test.tsx',22,0]];
const FACTS4=[['State','Waiting for you'],['Since','Wed 21:20 · ≥ 19h'],['Last event','Thu 14:12 · 2h ago'],['Branch','claude/dark-mode'],['PR','#91 · draft · review not asked'],['Checks','3 of 4 passed · 1 failed'],['Diff',`${add(186)} ${del(41)} · 9 files`],['Origin','claude.ai · acme/web · Work'],['Not reported by claude.ai: model, tokens, context, cost','',1]];

// ---------- Triage on a cloud ask. cls: mid | narrow | compact
function triageCloud(S,T,pos,cls,o={}){
 const compact=cls=='compact',narrow=cls=='narrow';
 const D=T.q?{ACT:ACT1,CHK:CHK1,COM:COM1,CH:CH1,FACTS:FACTS1,REC:REC1,MSG:MSG1}:{ACT:ACT4,CHK:CHK4,COM:COM4,CH:CH4,FACTS:FACTS4,REC:REC4,MSG:null};
 const why=o.why||(T.q?'here because: oldest ask (waiting ≥ 2d)':'here because: ask, waited ≥ 19h (asks weigh 4×)');
 const head=`<div class="phead row" style="${compact?'height:36px;padding:0 12px;gap:8px':''}"><span class="pos fn">${pos}</span>${m('ask')}<span class="ttl fn">${esc(T.title)}</span>${cw()}<span class="dim sm nw">${T.repo} · ${T.profile} · PR ${T.pr}</span><span class="grow"></span>${o.note?`<span class="xs fn" style="color:var(--yelfg)">${o.note}</span>`:''}${compact?'':`<span class="faint xs fn">${why}</span>`}</div>`;
 const card=awayCard(T,{attach:o.attach,opened:!!o.note});
 const keys=[['Enter','open on claude.ai'],...(o.attach?[['Shift+D','attach here…']]:[]),['Down','next'],['z','snooze'],['Shift+O','PR beside'],['a','archive…'],['m','mute'],['p','pin'],['.','all actions'],[',','menu']];
 const ks=compact?[keys[0],...keys.slice(o.attach?2:1,o.attach?4:3),['.','all actions (+5)'],[',','menu']]:narrow?[...keys.slice(0,o.attach?4:3),['a','archive…'],['.','all actions (+3)'],[',','menu']]:keys;
 const msg=D.MSG?lastBlk(D.MSG,T.read):'';
 if(compact){
  return line(S,'Triage','compact',{onstage:1,...o.line})+`<div class="stage"><div class="watched col" style="flex:1;min-height:0">${head}<div class="main" style="padding:10px 12px;gap:8px">${card}${msg}${actBlk(o.act?o.act:D.ACT,o.rows||10,{st:'flex:1;min-height:0;overflow:hidden',foot:'Start of what Neil has seen.'})}</div></div>${acts(ks,'','padding:0 12px;gap:10px')}</div>`}
 const side=narrow?340:440;
 const wideMain=!narrow;
 const noMsg=!D.MSG;
 const mainTop=wideMain&&noMsg?recapBlk(D.REC,'claude.ai · Wed 21:20'):wideMain?`<div class="row" style="gap:12px;align-items:stretch"><div class="grow col">${recapBlk(D.REC,'claude.ai · '+(T.q?'Tue 14:03':'Wed 21:20'),'flex:1')}</div><div style="width:400px;flex:none" class="col">${chgBlk(D.CH,14,'flex:1')}</div></div>`:recapBlk(D.REC.slice(0,1),'claude.ai · '+(T.q?'Tue 14:03':'Wed 21:20'));
 const low=wideMain?`<div class="row" style="gap:12px;align-items:stretch;flex:1;min-height:0">${actBlk(D.ACT,o.rows||14,{st:'flex:1;min-width:0;overflow:hidden'})}<div class="col" style="width:400px;flex:none;gap:12px;min-height:0;overflow:hidden">${noMsg?chgBlk(D.CH,14,'',1):''}${chkBlk(D.CHK)}${comBlk(D.COM)}</div></div>`:actBlk(D.ACT,o.rows||8,{st:'flex:1;min-height:0;overflow:hidden'});
 const right=narrow?`${factsBlk(D.FACTS,'cloud 12s · github 41s',{st:''})}${card}`:`${factsBlk(D.FACTS)}${upnext(o.up||[Q[1],Q[2],Q[3]],{two:1})}${o.aside?asideBlk(o.aside):''}<div class="grow"></div>${card}`;
 return line(S,'Triage',cls,{onstage:1,...o.line})+`<div class="stage"><div class="watched col" style="flex:1;min-height:0">${head}<div class="body"><div class="main" style="gap:${narrow?10:12}px">${mainTop}${msg}${low}</div><div class="side" style="width:${side}px;gap:${narrow?10:12}px">${right}</div></div></div>${acts(ks)}${o.over||''}</div>`}

// ---------- hosted ask (not watched): the round-5 look, for 45, 54, 56
const TAIL3=[['f','~/acme/infra  claude/cron-to-queues  local  profile Work'],['u','> Migrate the cron jobs to the queue runner, one job at a time'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Bash(git status -sb)  clean, 0 ahead'],['f','● Read(infra/cron/jobs.tf)  212 lines'],['f','● Grep("cron_job" infra/)  14 matches in 5 files'],['u','Fourteen jobs, three of them share a lock file. I will move the'],['u','independent ones first and keep the lock-file trio on cron.'],['f',''],['f','● Write(infra/queues/runner.tf)  +96'],['f','● Edit(infra/cron/jobs.tf)  +12 -58'],['f','● Bash(terraform validate)  ok'],['f','● Bash(terraform plan -out plan.bin)  11 to add, 14 to destroy'],['f','● Bash(terraform show plan.bin | head -40)'],['u','The plan replaces 14 cron entries with 11 queue consumers and'],['u','touches no running instance. It is ready to apply to staging.'],['f',''],['q','? Apply the terraform plan?  (y/n)']];
const hostedFacts=[['Checks','2 of 2 passed'],['Context','37%'],['Tokens','141k in / 19k out'],['Branch','4 commits ahead of main'],['Diff',`${add(204)} ${del(70)} · 6 files`],['PR','none yet']];
const hostedCard=(o={})=>{const will=o.lock?`<div class="lock col" style="gap:6px"><div class="row" style="gap:6px;flex-wrap:wrap">You typed ${kbd('z')} then ${kbd('y')}.</div><div class="wrap" style="max-width:none">An answer key must be the first key. All keys of this pane are off. ${kbd('Esc')} turns them on, then answer.</div></div>`
  :`<div class="will row"><span class="b" style="color:var(--fg)">Nothing selected.</span><span>Nothing is sent yet.</span></div><div class="row hk">${kbd('i')}<span class="dim sm">type a reply instead</span></div>`;
 return `<div class="dec col"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Decision</span><span class="grow"></span><span class="xs faint">asked 1d ago</span></div><div class="qn">Apply the terraform plan?</div><div class="row" style="gap:8px">${[['y','Yes'],['n','No']].map(([k,t])=>`<div class="grow"><div class="opt row${o.lock?' ':''}" style="${o.lock?'color:var(--faint);border-color:var(--bd)':''}"><kbd>${k}</kbd><span class="grow nw">${t}</span></div></div>`).join('')}</div>${will}</div>`};
function hostedTriage(S,pos,o={}){
 const lk=!!o.lock;
 const ks=[['y','yes',lk],['n','no',lk],['Enter','send',true],['i','reply',lk],['t','terminal',lk],['Down','next',lk],['z','snooze',lk],['Shift+O','PR beside',lk],['f','follow up…',lk],['a','archive…',lk],['.','all actions',lk],[',','menu',lk]];
 const acs=lk?[['Esc','turn the keys on'],...ks]:ks;
 return line(S,o.mode||'Triage','mid',{onstage:1,next:o.next,chip:o.chip,...o.line})+`<div class="stage"><div class="phead row"><span class="pos fn">${pos}</span>${m('ask')}<span class="ttl fn">Migrate cron to queues</span><span class="dim sm nw">acme/infra · local · Work</span><span class="grow"></span><span class="faint xs fn">${o.why||'here because: oldest ask here (1d)'}</span></div>
 <div class="body"><div class="main">${recapBlk(['Moved 11 of the 14 cron jobs to the queue runner. Three jobs share a lock file and stay on cron for now.','The plan was validated; it touches no running instance.'],'')}<div class="tailbox"><div class="tailhead row"><span class="cap">Session tail</span><span class="faint xs grow nw">claude/cron-to-queues</span><span class="faint xs">live · </span>${kbd('/')}<span class="faint xs">search</span></div><div class="tailbody term">${tl(TAIL3)}</div></div></div>
 <div class="side" style="width:400px">${factsBlk(hostedFacts,'local · now')}${upnext(o.up||[Q[3],Q[4],Q[5]])}${o.aside?asideBlk(o.aside):''}<div class="grow"></div>${hostedCard({lock:lk})}</div></div>${acts(acs)}${o.over||''}</div>`}

// ---------- shared pieces for panes
const sname=(()=>{const V=['Add','Fix','Refactor','Document','Speed up','Trim','Port','Rename','Cache','Split','Harden','Migrate','Tidy','Audit','Upgrade'],O=['rate limiter','export job','login form','search index','billing webhooks','avatar route','audit log','config loader','session store','retry queue','image resizer','feature flags','email templates','cron runner','health checks','CSV import','token expiry','error pages','metrics exporter','release notes'];let i=0;return()=>{const j=(i++*7+3)%300;return V[j%15]+' '+O[(j*13+Math.floor(j/15))%20]}})();
const files3=[['src/router/read.rs',148,0],['src/router/write.rs',131,0],['src/router/mod.rs',14,286],['tests/router/fixtures.rs',6,6]];
const chk3=[['passed','lint','12s'],['passed','build','51s'],['passed','unit tests','1m 18s'],['running','integration tests','2m'],['queued','docs check','']];
const prPane=(num_,o={})=>`<div class="pane"><div class="pnh row"><span class="pn fn">${num_}</span>${kt('PR')}<span class="b nw">${o.title||'Split the router module'}</span><span class="faint xs nw">${o.id||'#489'} · draft · github 41s ago</span></div>
 <div class="col" style="flex:1;min-height:0;padding:12px 14px;gap:10px;overflow:hidden"><div class="row b" style="gap:8px;font-size:14px">${m('pend')}${o.head||'Checks running: 3 of 5 done'}</div>
 ${sec('Description','',`<div class="prose" style="padding:2px 0;max-width:none">${o.desc||'Splits the router into read, write and nested modules. Behaviour is unchanged; 44 router tests pass.'}</div>`)}
 ${chkBlk(o.chk||chk3,'')}
 ${sec('Files',`<span class="xs faint">4 files · <span class="add mono">+299</span> <span class="del mono">−292</span></span>`,`<div class="tbl">${(o.files||files3).map(([p,a,d],i)=>`<div class="tr row${i?'':' first'}"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono" style="width:40px;text-align:right">+${a}</span><span class="del xs mono" style="width:44px;text-align:right">−${d}</span></div>`).join('')}</div>`)}
 <div class="blk col"><span class="cap">Review</span><div class="sm dim">Not requested yet. It is a draft.</div></div>
 ${o.more||''}</div></div>`;

// ---------- PAGES

page('40-triage-cloud-ask',1440,900,triageCloud(F2,T1,P(F2,1),'mid',{attach:1,rows:16,line:{next:[Q[1]]}}));
page('41-triage-cloud-ask-no-text-no-attach',1440,900,triageCloud(F2,T4,P(F2,4),'mid',{attach:0,rows:22,up:[Q[4],Q[5],Q[6]],line:{next:[Q[4]]}}));
// ===PAGES===

// ===RUNNER===
// Checks that fail the build: text under 11 px; a bar that overflows; a prose line over 110 characters; a fixed-width cell narrower than its text;
// every count (regCheck); "1 asks"; the words live / tail / terminal inside a .watched container; an answer or terminal key cap inside a .watched container.
(async()=>{const {chromium}=require('playwright');const b=await chromium.launch();const only=process.argv[2];const SHOT=path.resolve(D,'../../../../../tools/blitz-shot/target/release/blitz-shot');
const haveBlitz=fs.existsSync(SHOT)&&!process.env.NO_BLITZ;let bad=0;const tab=[];
fs.mkdirSync(path.join(D,'blitz'),{recursive:true});fs.mkdirSync(path.join(D,'blitz-light'),{recursive:true});
for(const [name,p] of Object.entries(pages)){if(only&&!name.includes(only))continue;const file=path.join(D,name+'.html');fs.writeFileSync(file,p.html);
 const pg=await b.newPage({viewport:{width:p.w*p.zoom,height:p.h*p.zoom},deviceScaleFactor:1});await pg.goto('file://'+file);
 const st=await pg.evaluate(()=>{let small=0;const over=[],long=[],cells=[],word=[],keys=[];
  for(const e of document.querySelectorAll('.app *')){const s=getComputedStyle(e);const own=[...e.childNodes].some(c=>c.nodeType==3&&c.textContent.trim());
   if(own&&parseFloat(s.fontSize)<11)small++;
   if(own&&e.style.width&&e.scrollWidth>e.clientWidth+1&&s.overflow!='hidden')cells.push(e.textContent.trim().slice(0,24)+' '+e.scrollWidth+'>'+e.clientWidth);
   if(own&&s.whiteSpace=='normal'&&s.display!='inline'&&!e.closest('.term')){const tw=document.createTreeWalker(e,NodeFilter.SHOW_TEXT),r=document.createRange(),ys=[];let t;
    while(t=tw.nextNode())for(let i=0;i<t.length;i++){r.setStart(t,i);r.setEnd(t,i+1);const q=r.getClientRects()[0];if(q&&q.width)ys.push(q.top+q.height/2)}
    ys.sort((a,c)=>a-c);let mx=0,run=0,last=-99;for(const y of ys){if(y-last>8){run=0}run++;last=y;mx=Math.max(mx,run)}
    if(mx>110)long.push(mx+' chars: '+e.textContent.trim().slice(0,30))}}
  for(const e of document.querySelectorAll('.line,.acts,.phead,.strip,.pnh,.lhead'))if(e.scrollWidth>e.clientWidth+1)over.push(e.className+' '+e.scrollWidth+'>'+e.clientWidth);
  const txt=document.querySelector('.app').textContent;const one=/\b1 asks\b/.test(txt);
  for(const w of document.querySelectorAll('.watched')){const mm=w.textContent.match(/\b(live|tail|terminal)\b/i);if(mm)word.push(mm[0]+' in '+w.textContent.slice(Math.max(0,mm.index-20),mm.index+20));
   for(const k of w.querySelectorAll('kbd')){const t=k.textContent.trim();if(['y','n','i','t','f','b','g','x','Shift+X'].includes(t))keys.push(t)}}
  return {nodes:document.querySelectorAll('.app *').length,small,over,long,cells,one,word,keys}});
 const fails=[st.small?'TEXT<11: '+st.small:'',st.over.length?'OVERFLOW '+st.over.join(' | '):'',st.long.length?'LINE>110 '+st.long.join(' | '):'',st.cells.length?'CELL '+st.cells.join(' | '):'',st.one?'"1 asks"':'',st.word.length?'WATCHED WORD '+st.word.join(' | '):'',st.keys.length?'WATCHED KEY '+st.keys.join(','):''].filter(Boolean);
 if(fails.length)bad++;
 await pg.screenshot({path:path.join(D,name+'.png')});await pg.close();
 let bz='';if(haveBlitz){const {execFileSync}=require('child_process');const run=(inp,out)=>execFileSync(SHOT,[inp,out,'--width',String(p.w*p.zoom),'--height',String(p.h*p.zoom),'--dark'],{encoding:'utf8'}).trim();
  bz=run(file,path.join(D,'blitz',name+'.png'));
  if(name.startsWith('40-')){const lf=path.join(D,name+'.light.tmp.html');fs.writeFileSync(lf,p.html.replace(/<html( class="light")?>/,'<html class="light">'));run(lf,path.join(D,'blitz-light',name+'.png'));fs.unlinkSync(lf)}}
 const g=k=>(bz.match(new RegExp(k+'=([0-9.]+)'))||[])[1]||'';
 tab.push(`| ${name} | ${p.w} × ${p.h}${p.zoom>1?' × '+p.zoom:''} | ${st.nodes} | ${g('nodes')} | ${g('layout_ms')} | ${g('paint_ms')} |`);
 console.log(name,p.w+'x'+p.h,'elements',st.nodes,bz,fails.join('  '))}
await b.close();
if(!only){fs.writeFileSync(path.join(D,'stats-cloud.md'),'| Page | Size | Elements (Chrome) | Nodes (Blitz) | Layout ms | Paint ms |\n|---|---|---|---|---|---|\n'+tab.join('\n')+'\n');
 const keys=['total','ask','here','stuck','pr','run','config','opened','mov','rev','quiet','sessions','cloudn','localn','onstage','shown','rest','hidden','other'];
 fs.writeFileSync(path.join(D,'counts-cloud.md'),'| Page | '+keys.join(' | ')+' |\n|---|'+keys.map(()=>'---').join('|')+'|\n'+Object.entries(COUNTS).map(([k,r])=>`| ${k} | `+keys.map(x=>x in r?r[x]:'').join(' | ')+' |').join('\n')+'\n')}
if(bad){console.error(bad+' page(s) fail a check');process.exit(1)}})();
