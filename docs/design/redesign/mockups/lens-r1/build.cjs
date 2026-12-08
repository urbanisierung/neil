// Lens round 1: Sessions lens redesign (stage-spec 9.3). node build.cjs [name-part]
// -> *.html, *.png (Chromium), blitz/*.png, stats.md. Demo data only. Tokens: ../round7/tokens.cjs.
const fs=require('fs'),path=require('path'),assert=require('assert');const D=__dirname;
const {css}=require('../round7/tokens.cjs');
const esc=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const num=n=>n.toLocaleString('en-US');
const m=c=>`<div class="m ${c}"></div>`;
const kbd=k=>`<kbd>${esc(k)}</kbd>`;
const kl=(k,l)=>`<span class="kl row">${kbd(k)}${l?`<span>${l}</span>`:''}</span>`;
const askw=v=>v==1?'ask':'asks';
const kt=k=>`<span class="kt row">${k=='ask'||k=='stuck'?m(k):''}${k}</span>`;
const tl=ls=>ls.map(([c,t])=>`<div class="tl ${c}">${esc(t)||' '}</div>`).join('');
const cut=(t,k)=>t.length>k?t.slice(0,k-1)+'…':t;

const pages={};
const page=(name,w,h,inner)=>{regCheck(name);assert(!/\b1\s*asks\b/.test(inner.replace(/<[^>]*>/g,'')),name+': "1 asks"');
 pages[name]={w,h,zoom:1,html:`<!doctype html><html><head><meta charset="utf-8"><title>${name}</title><style>:root{${css(0)};--mono:"JetBrains Mono","DejaVu Sans Mono",monospace}</style><link rel="stylesheet" href="stage.css"></head><body><div class="app" style="width:${w}px;height:${h}px">${inner}</div></body></html>`}};

// ---------- count registry: a count that a page prints twice must agree; sums must hold.
let REG={};
const n=(key,val)=>{if(key in REG)assert.strictEqual(REG[key],val,`count "${key}" printed as ${REG[key]} and ${val}`);REG[key]=val;return typeof val=='number'?num(val):val};
function regCheck(name){const r=REG;REG={};const has=k=>k in r;
 if(has('total')&&['ask','stuck','pr','run','config'].every(has))assert.equal(r.ask+r.stuck+r.pr+r.run+r.config,r.total,name+': kinds != total');
 if(has('sessions')&&['ask','stuck','mov','rev','quiet'].every(has))assert.equal(r.ask+r.stuck+r.mov+r.rev+r.quiet,r.sessions,name+': states != sessions');
 if(has('rest'))assert.equal(r.rest,r.total-r.onstage-r.shown,name+': +n != total - on stage - shown');
 if(has('cl')&&has('lo')&&has('sessions'))assert.equal(r.cl+r.lo,r.sessions,name+': cl+lo != sessions')}

// ---------- the Line (trimmed from round 7). cls: wide | mid | narrow
function line(S,cls,o={}){
 const k=S.k,f=S.f,w=cls=='wide'||cls=='mid';
 const c=(key,v,mark,word)=>`<span class="cnt row fn${v?'':' zero'}">${mark}<b>${n(key,v)}</b>${word||''}</span>`;
 const tot=`<span class="tot row fn">${n('total',S.total)} waiting${S.oldest?`<span>· oldest ${S.oldest}</span>`:''}</span>`;
 const kinds=c('ask',k.ask,m('ask'),w?' '+askw(k.ask):'')+c('stuck',k.stuck,m('stuck'),w?' stuck':'')+c('pr',k.pr,kt('PR'))+c('run',k.run,kt('run'))+c('config',k.config,kt('config'));
 const fleet=`<div class="sep"></div>`+c('mov',f.mov,m('mov'),w?' moving':'')+c('rev',f.rev,m('rev'),w?' review':'')+c('quiet',f.quiet,m('quiet'),w?' quiet':'');
 const prof=cls=='wide'?`<div class="sep"></div><span class="dim fn">${S.prof.map(p=>`${p[0]} <b style="color:var(--fg)">${p[1]}</b>`).join(' · ')}</span>`:'';
 const nn=cls=='wide'?2:cls=='mid'?1:0,nx=S.next.slice(0,nn),rest=S.total-0-nx.length;
 n('onstage',0);
 const next=nn&&nx.length?`<div class="sep"></div><span class="row grow nw" style="gap:8px"><span class="faint">next</span>${nx.map(i=>`${kt(i.kind)}<span class="dim">${esc(i.title)} · ${i.repo} · ${i.age}</span><span class="faint">›</span>`).join('')}<span class="faint">+${n('rest',rest)}</span></span>`:'<span class="grow"></span>';
 if(nn&&nx.length)n('shown',nx.length);
 const usage=`<div class="pill row fn">5h <b>62%</b>${w?' <span class="faint">·</span> 7d <b>31%</b>':''}</div>`;
 return `<div class="line row"><span class="neilbtn row fn">Neil <span class="xs">▾</span></span><span class="mode row">Sessions</span><div class="sep"></div>${tot}${kinds}${fleet}${prof}${next}${usage}</div>`}
const acts=arr=>`<div class="acts row">${arr.map(a=>kl(...a)).join('')}<span class="grow"></span></div>`;
const END=[['.','all actions'],[',','menu'],['Esc','back']];
const KEYS={
 hosted:[['Enter','open'],['/','filter'],['Space','mark'],['t','terminal view'],['Shift+Down','snooze'],['Shift+Up','pin'],['[ ]','group'],['h l','fold'],['a','archive…'],...END],
 watched:[['Enter','open'],['/','filter'],['Space','mark'],['[ ]','group'],['h l','fold'],['a','archive…'],...END],
 title:n=>[['Enter','show its '+n],['/','filter'],['Space','mark'],['[ ]','group'],['h l','fold'],['a','archive…'],...END]};

// ---------- title key (stage-spec 9.3)
const tkey=t=>{t=t.trim();for(;;){const u=t.replace(/\s*(\(\d{1,4}\)|\[\d{1,4}\])$/,'');if(u==t)break;t=u.trim()}return t.replace(/[.…]$/,'').toLowerCase().replace(/\s+/g,' ')};
assert.equal(tkey('Add the CSV import (12)'),tkey('Add the CSV import (7)'));

// ---------- row builders. Each returns {lines, html}
const ud=on=>`<span class="ud${on?'':' no'}"></span>`;
const whc=w=>`<span class="wh">${w}</span>`;
const agec=a=>`<span class="age fn" style="width:38px;text-align:right">${a}</span>`;
const R=(lines,html)=>({lines,html});
const sessRow=o=>R(1,`<div class="r1 row${o.sel?' sel':''}" style="padding-left:${o.ind?7:14}px">${o.ind?'<span class="ind"></span>':''}${m(o.st)}<span class="grow nw${o.sel?' b':''}">${esc(o.t)}</span>${o.kids?`<span class="faint xs fn">${o.open?'▾':'▸'} +${o.kids}</span>`:''}${o.br?`<span class="mono xs faint fn" style="width:${o.bw||200}px">${esc(cut(o.br,Math.floor((o.bw||200)/6.7)))}</span>`:''}${ud(o.un)}${whc(o.w)}${agec(o.age)}</div>`);
const titleRow=o=>{const sl=(st,v)=>`<span class="sl row">${v?m(st)+'<span>'+v+'</span>':''}</span>`;
 return R(1,`<div class="r1 row${o.sel?' sel':''}" data-n="${o.n}" style="padding-left:14px"><span class="faint fn" style="width:10px">${o.open?'▾':'▸'}</span><span class="grow nw${o.sel?' b':''}">${esc(o.t)}</span><span class="dim xs fn xn" style="width:36px;text-align:right">× ${o.n}</span>${sl('rev',o.rev)}${sl('mov',o.mov)}${sl('quiet',o.quiet)}<span class="faint xs fn" style="width:60px">${o.above?'+'+o.above+' above':''}</span>${whc(o.w)}${agec(o.age)}</div>`)};
const needRow=o=>R(2,`<div class="nr${o.sel?' sel':''}"><div class="l1 row">${m(o.st)}<span class="grow nw b">${esc(o.t)}</span>${ud(o.un)}<span class="wh">${o.w}</span><span class="dim xs fn" style="width:50px;text-align:right">${o.wait}</span></div><div class="l2 row"><span class="fn" style="width:10px"></span><span class="grow nw${o.st=='stuck'?' yel':''}">${esc(o.reason)} · ${o.repo}${o.prof?' · '+o.prof:''}</span></div></div>`);
const groupHead=(name,total,cs)=>R(1,`<div class="sh row" style="border-top:1px solid var(--bd)"><span class="b fn">▾ ${esc(name)}</span><span class="dim xs fn">${num(total)}</span><span class="grow"></span>${cs.filter(c=>c[1]>0).map(([k,x])=>`<span class="row fn dim xs" style="gap:4px">${m(k)}${num(x)}</span>`).join('')}</div>`);
const needHead=txt=>R(1,`<div class="sh nh row"><span class="b">${txt}</span></div>`);
const contHead=name=>R(1,`<div class="sh cont row"><span class="fn">${esc(name)}</span><span class="xs">· continued</span></div>`);
const fold=(t,o={})=>R(1,`<div class="r1 row dim sm" style="padding-left:14px"><span class="faint fn" style="width:10px">▸</span>${o.cb?'<span class="cb"></span>':''}<span class="nw grow">${t}</span>${o.extra||''}</div>`);
const moreLine=t=>fold(t,{extra:`<span class="row fn faint xs hk">${kbd('l')}<span>unfold</span></span>`});
const col=(rows,per,w)=>{const L=rows.reduce((a,r)=>a+r.lines,0);assert(L<=per,`column has ${L} lines, room for ${per}`);return {L,html:`<div class="lcol" style="width:${w}px">${rows.map(r=>r.html).join('')}</div>`}};

// ---------- demo data: the big fleet (2,015)
const VERBS=['Add','Fix','Speed up','Clean up','Document','Test','Refactor','Harden','Profile'];
const OBJS=['the billing export','the search index','the login form','the audit log','the image cache','the rate limiter','the email digest','the CSV import'];
const T72=Array.from({length:72},(_,i)=>VERBS[i%9]+' '+OBJS[(i%9+Math.floor(i/9))%8]);
const SINGLES=['Pin the minor versions','Drop the legacy flags','Move logs to JSON','Reuse the HTTP client','Cap the upload size','Serve static from the edge','Warm the search cache','Tune the pool size'];
const AGES=['57s','12s','4m','31s','2m','9m','1m','14m','3m','22m','48s','6m','1h','41m','5m','17m'];
const slug=t=>t.toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-|-$/g,'');
const slugS=t=>slug(t).replace(/^(speed-up|clean-up|[a-z]+)-(the-)?/,'');
const apiEntries=(()=>{const E=[];
 T72.forEach((t,i)=>{if(t=='Add the CSV import'){E.push({t,n:12,rev:2,mov:3,quiet:7,above:2,w:'cl',age:'57s'});return}
  if((i*7)%11>=8)return;const nn=2+((i*5+3)%12),r=Math.min(nn,(i*7)%4),mv=Math.min(nn-r,(i*5)%5),q=nn-r-mv;
  E.push({t,n:nn,rev:r,mov:mv,quiet:q,above:i%6==0?1+i%3:0,w:i%5==0?'mix':i%3==0?'lo':'cl',age:AGES[i%16]})});
 SINGLES.forEach((t,i)=>E.push({t,single:true,st:['mov','rev','quiet','mov'][i%4],w:i%3==0?'lo':'cl',age:AGES[(i*3+2)%16],kids:i==4?2:0,un:i==2}));
 E.sort((a,b)=>tkey(a.t)<tkey(b.t)?-1:1);return E})();
const seq=E=>E.map(e=>e.single?sessRow({st:e.st,t:e.t,w:e.w,age:e.age,kids:e.kids,un:e.un}):titleRow(e));
const memberOf=(e,k)=>({t:k?`${e.t} (${k+1})`:e.t,br:'claude/'+slugS(e.t)+(k?'-'+(k+1):'')});

// needs-you rows of the big fleet, in queue order (rank = wait x weight; ask 4, stuck 2)
const NT=['Rotate auth tokens','Add the CSV import (3)','Migrate cron to queues','Upgrade axum','Bump dependencies','Rename the sessions table','Add the CSV import (9)','Cache the avatar route','Trim the Docker image','Tidy the CI cache','Audit the retry queue','Split the billing webhooks','Port the cron runner','Migrate the config loader','Rotate the signing keys','Bump the sqlx version','Typed error codes','Rename the health checks'];
const NOM=[13600,12400,10800,9600,8400,7200,6000,5200,4400,3600,3100,2800,2560,2360,2160,2000,1880,1760];
const fmtw=mm=>mm>=1440?Math.floor(mm/1440)+'d':mm>=60?Math.floor(mm/60)+'h':mm+'m';
const REPO3=['acme/api','acme/web','acme/infra'];
const needs=NT.map((t,j)=>{const stuck=[4,9,14].includes(j),lo=[3,8,13].includes(j),mm=NOM[j]/(stuck?2:4);
 const repo=/CSV|Rotate auth|Upgrade axum|Typed|sqlx/.test(t)?'acme/api':REPO3[j%3];
 const reason=stuck?(lo?'stalled · no output for 1h':j==4?'CI failed · #479':'no event for 3h'):lo?['asks a question','needs a permission','asks to run a command locally'][j%3]:['asks a question','needs a permission'][j%2]+' · on claude.ai';
 return {st:stuck?'stuck':'ask',t,repo,reason,w:lo?'lo':'cl',wait:(lo?'':'≥ ')+fmtw(mm),prof:j%5==2?'Personal':'Work',un:j%4==1,kind:stuck?'stuck':'ask',title:t,age:fmtw(mm),mm}});
const FB={total:312,oldest:'2d',k:{ask:247,stuck:65,pr:0,run:0,config:0},f:{mov:263,rev:158,quiet:1282},prof:[['Work',241],['Personal',71]],next:needs.slice(0,3)};
assert.equal(FB.prof.reduce((a,p)=>a+p[1],0),FB.total);assert.equal(FB.k.ask+FB.k.stuck,FB.total);
const REPOS={api:[112,28,71,120,620],web:[96,24,58,98,410],infra:[39,13,29,45,252]};
const rc=r=>[['ask',REPOS[r][0]],['stuck',REPOS[r][1]],['rev',REPOS[r][2]],['mov',REPOS[r][3]],['quiet',REPOS[r][4]]];
const rsum=r=>REPOS[r].reduce((a,b)=>a+b,0);
const colsum=i=>Object.values(REPOS).reduce((a,r)=>a+r[i],0);
assert.deepEqual([0,1,2,3,4].map(colsum),[247,65,158,263,1282]);assert.equal(rsum('api')+rsum('web')+rsum('infra'),2015);

// ---------- lens head
function lhead(o){const {S,fleet}=o;const sb=(key,v,mk,word)=>`<span class="sb row${v?'':' zero'}">${mk}<b>${n(key,v)}</b>${word}</span>`;
 const f=S.f,k=S.k;
 const counts=sb('ask',k.ask,m('ask'),' '+askw(k.ask))+sb('stuck',k.stuck,m('stuck'),' stuck')+sb('rev',f.rev,m('rev'),o.short?'':' review')+sb('mov',f.mov,m('mov'),o.short?'':' moving')+sb('quiet',f.quiet,m('quiet'),o.short?'':' quiet');
 return `<div class="lhead row" style="gap:${o.gap||8}px;padding:0 10px"><span class="t fn">Sessions</span><div class="flt row fn"><kbd>/</kbd><span>filter: title, repo, branch, state</span></div><span class="b fn">${n('sessions',fleet.total)}</span>${counts}${o.noloc?'':`<span class="dim sm fn">${n('cl',fleet.cl)} cloud (cl) · ${n('lo',fleet.lo)} local (lo)</span>`}<span class="grow"></span><span class="faint xs nw fn">${o.layout?'by repository · name · ':''}${o.rows}</span>${o.src?`<span class="faint xs nw fn">${o.src}</span>`:''}</div>`}

// ---------- peeks
const kv=(k,v,first)=>`<div class="kv row"${first?' style="border-top:none"':''}><span class="k">${k}</span><span class="grow nw">${v}</span></div>`;
const rtc=(a,b,c)=>`<div class="rt row"><span class="grow nw">${a}</span>${b||''}${c||''}</div>`;
const secH=(cap,right)=>`<div class="sech row"><span class="cap">${cap}</span><span class="grow"></span>${right||''}</div>`;
const plus=(a,d)=>`<span class="add mono xs fn" style="width:40px;text-align:right">+${a}</span><span class="del mono xs fn" style="width:40px;text-align:right">−${d}</span>`;
const sh=[['f','~/acme/api  split-router-module'],['u','> Split the router module: read and write routes in their own files'],['f',''],['f','● Read(src/router/mod.rs)  412 lines'],['f','● Grep("Router::new" src/)  6 matches in 3 files'],['u','The read and write routes share one 412-line file. I will move'],['u','each group into its own module and keep the public paths.'],['f',''],['f','● Write(src/router/read.rs)  +148'],['f','● Write(src/router/write.rs)  +131'],['f','● Edit(src/router/mod.rs)  +14 -286'],['f','● Bash(cargo check -p api)  ok'],['f','● Edit(tests/router/fixtures.rs)  +6 -6'],['f',''],['u','$ cargo test -p api router'],['f','   Compiling api v0.14.2 (/home/dev/acme/api)'],['f','    Finished test profile in 6.2s'],['f','running 44 tests'],['f','test router::read::tests::lists_with_cursor ... ok'],['f','test router::read::tests::search_paginates ... ok'],['f','test router::write::tests::create_returns_201 ... ok'],['f','test router::write::tests::rejects_stale_etag ... ok'],['f','test router::nested::mounts_under_prefix ... ok'],['f','test result: ok. 44 passed; 0 failed; finished in 1.84s'],['f',''],['u','$ git status -sb'],['f','## split-router-module...origin/split-router-module [ahead 2]'],['f',' M src/router/read.rs'],['f',' M tests/router/fixtures.rs'],['f',''],['u','$ git diff --stat'],['f',' src/router/read.rs        | 4 +++-'],['f',' tests/router/fixtures.rs  | 12 ++++++------'],['f',' 2 files changed, 9 insertions(+), 7 deletions(-)'],['f','']];
const f3=[['src/router/read.rs',148,0],['src/router/write.rs',131,0],['src/router/mod.rs',14,286]];
const chk3=[['lint','passed','12s'],['build','passed','51s'],['unit tests','passed','1m 18s'],['integration tests','running','2m'],['docs check','queued','']];
const stw=s=>s=='passed'?'<span class="ok xs fn" style="width:60px">passed</span>':s=='running'?'<span class="dim xs fn" style="width:60px">running</span>':'<span class="faint xs fn" style="width:60px">queued</span>';
function hostedPeek(){
 const left=`<div class="col" style="width:540px;flex:none;gap:10px;min-height:0"><div class="row" style="gap:10px">${m('mov')}<span class="ttl nw">Split the router module</span><span class="dim sm fn">moving · 55s ago</span></div>
<div class="dim sm nw">acme/api · lo · split-router-module · Work</div>
<div class="blk row" style="padding:8px 14px"><span><b class="ok">Working.</b> 4 commits in the last hour.</span></div>
<div class="tailbox"><div class="tailhead row"><span class="cap">Terminal</span><span class="faint xs grow nw">lo · last 32 lines</span></div><div class="tailbody term" style="justify-content:flex-start">${tl(sh.slice(-32))}</div></div></div>`;
 const right=`<div class="col grow" style="gap:12px;min-height:0">
<div class="sec">${secH('Changed','<span class="faint xs">4 files · <span class="add mono">+299</span> <span class="del mono">−292</span></span>')}
${[['a41f9c2','Move read routes into router/read.rs'],['7be03d1','Move write routes into router/write.rs'],['c90e5a8','Mount nested routers under the prefix']].map(([h,s],i)=>`<div class="rt row${i?'':' first'}"><span class="mono xs faint fn" style="width:56px">${h}</span><span class="grow nw">${s}</span></div>`).join('')}
${f3.map(([p,a,d])=>`<div class="rt row"><span class="mono xs dim grow nw">${p}</span>${plus(a,d)}</div>`).join('')}
<div class="rt row"><span class="faint xs grow nw">+1 more file · 4 commits ahead of main</span></div></div>
<div class="sec">${secH('Checks','<span class="faint xs">#489 · 3 of 5 passed</span>')}${chk3.map(([a,s,t],i)=>`<div class="rt row${i?'':' first'}"><span class="grow nw">${a}</span>${stw(s)}<span class="faint xs mono fn" style="width:48px;text-align:right">${t}</span></div>`).join('')}</div>
<div class="sec">${secH('Facts')}${[['Repository','acme/api'],['Branch','<span class="mono xs">split-router-module</span>'],['PR','#489 · draft'],['Profile','Work'],['Group','by repository'],['Started','2h 10m ago'],['Context','41%'],['Tokens','182k in / 24k out']].map(([k,v],i)=>kv(k,v,i==0)).join('')}</div></div>`;
 return `<div class="peek"><div class="row" style="gap:16px;align-items:stretch;flex:1;min-height:0">${left}${right}</div></div>`}

function titlePeek(e,o){const W=o.w,sess=[];let k=0;
 const st=[...Array(e.rev).fill('rev'),...Array(e.mov).fill('mov'),...Array(e.quiet).fill('quiet')];
 const SW={rev:i=>'review · #'+(471+i*3),mov:()=>'moving',quiet:i=>i%2?'quiet · no commits':'quiet · '+(2+i)+' ahead'};
 const shown=st.slice(0,12);
 const cnt=(mk,v,w)=>v?`<span class="row fn" style="gap:5px">${m(mk)}<b>${v}</b><span class="dim">${w}</span></span>`:'';
 const bw=o.bw;
 return `<div class="peek" style="gap:10px"><span class="ttl nw">${esc(e.t)}</span><div class="dim sm nw">${e.n} sessions · ${esc(e.t)} · acme/api</div>
<div class="row sm" style="gap:16px">${cnt('rev',e.rev,'review')}${cnt('mov',e.mov,'moving')}${cnt('quiet',e.quiet,'quiet')}</div>
<div class="sec" style="margin-top:4px"><div class="rt row first" style="height:24px"><span class="fn" style="width:10px"></span><span class="cap grow">Branch</span><span class="cap fn" style="width:${o.sw}px">State</span><span class="cap fn" style="width:44px">Where</span><span class="cap fn" style="width:38px;text-align:right">Age</span></div>
${shown.map((s,i)=>{const w=e.w=='mix'?(i%2?'lo':'cl'):e.w;return `<div class="rt row"><span class="fn" style="width:10px">${m(s)}</span><span class="mono xs dim grow nw">${esc(cut((W<500?'':'claude/')+slugS(e.t)+(i?'-'+(i+1):''),Math.floor(bw/6.7)))}</span><span class="xs dim fn" style="width:${o.sw}px">${SW[s](i)}</span><span class="mono xs faint fn" style="width:44px">${w}</span>${agec(AGES[(i*3+e.n)%16])}</div>`}).join('')}
${e.n>12?`<div class="rt row"><span class="faint xs">+${e.n-12} more</span></div>`:''}</div>
${e.above?`<div class="dim sm" style="margin-top:4px">${e.above} more are in Needs you</div>`:''}</div>`}

// watched peek (cloud): no last message, no live view
function watchedPeek(){
 const act=[['Edited src/auth/verify.rs','14s'],['Ran the auth tests · 61 passed','41s'],['Edited src/auth/issue.rs × 3','1m'],['Read docs/auth.md','2m'],['Searched legacy_tokens · 9 matches','3m'],['Read src/auth/tokens.rs','4m'],['Stopped to ask you','12m']];
 return `<div class="peek watched" style="gap:6px;padding:12px 16px">
<div class="row" style="gap:10px;height:24px"><span class="ttl nw">Rotate auth tokens</span><span class="kt row fn">CLOUD</span></div>
<div class="blk row" style="height:52px;padding:0 12px;gap:10px;border:2px solid var(--redbd);background:var(--cardr)">${m('ask')}<div class="col grow" style="gap:1px"><span class="b" style="font-size:16px">Asks a question</span><span class="dim xs">waiting ≥ 2d · 3 checks passed</span></div></div>
<div class="sm" style="line-height:1.35">Asks a question. Enter shows it on the stage.</div>
<div class="dim sm">asks a question · on claude.ai</div>
<div class="sec">${secH('Activity','<span class="faint xs">cloud 12s ago · github 2m ago</span>')}${act.slice(0,6).map(([t,a],i)=>`<div class="rt row${i?'':' first'}"><span class="grow nw">${t}</span><span class="age fn" style="width:30px;text-align:right">${a}</span></div>`).join('')}</div>
<div class="sec">${secH('Changed','<span class="faint xs">github 2m ago · <span class="add mono">+212</span> <span class="del mono">−54</span></span>')}
<div class="rt row first"><span class="mono xs faint fn" style="width:56px">e5d20b7</span><span class="grow nw">Dual-read old and new tokens</span></div>
<div class="rt row"><span class="mono xs dim grow nw">src/auth/verify.rs</span>${plus(112,38)}</div></div>
<div class="sec">${secH('Checks','<span class="faint xs">github 2m ago</span>')}${[['lint','passed','12s'],['unit tests','passed','1m 18s'],['integration tests','running','2m']].map(([a,s,t],i)=>`<div class="rt row${i?'':' first'}"><span class="grow nw">${a}</span>${stw(s)}<span class="faint xs mono fn" style="width:48px;text-align:right">${t}</span></div>`).join('')}</div>
<div class="sec">${secH('Facts')}${[['Repository','acme/api'],['Branch','<span class="mono xs">claude/rotate-auth-tokens</span>'],['PR','#482 · draft']].map(([k,v],i)=>kv(k,v,i==0)).join('')}<div class="faint xs" style="padding-top:4px;border-top:1px solid var(--bd)">Not reported by claude.ai: model, tokens, context, cost</div></div></div>`}

// =====================================================================================
// 12-lens-sessions: 1440 x 900, the small fleet (15). One column of 480; the peek takes the rest.
{
 const fleet={total:15,cl:13,lo:2};
 const nr=[
  {st:'ask',t:'Dark mode for settings',repo:'acme/web',reason:'needs a permission · on claude.ai',w:'cl',wait:'≥ 40m',un:true},
  {st:'stuck',t:'Fix flaky upload test',repo:'acme/web',reason:'stalled · no output for 1h',w:'lo',wait:'1h'},
  {st:'stuck',t:'Paginate list endpoints',repo:'acme/api',reason:'CI failed · #479',w:'cl',wait:'≥ 31m'},
  {st:'ask',t:'Rotate auth tokens',repo:'Auth epic',reason:'asks a question · on claude.ai',w:'cl',wait:'≥ 9m',un:true}];
 const S={total:4,oldest:'1h',k:{ask:2,stuck:2,pr:0,run:0,config:0},f:{mov:10,rev:0,quiet:1},prof:[['Work',4]],
  next:[{kind:'ask',title:'Dark mode for settings',repo:'web',age:'40m'}]};
 const rows1=[needHead('Needs you · 4 · oldest 1h'),...nr.map(needRow),
  groupHead('Auth epic',4,[['ask',1],['mov',3]]),
  sessRow({st:'mov',t:'Issue tokens from v2',w:'cl',age:'12s'}),sessRow({st:'mov',t:'Dual-read old and new tokens',w:'cl',age:'41s',un:true}),sessRow({st:'mov',t:'Backfill the tokens table',w:'cl',age:'5m'}),
  groupHead('acme/api',8,[['stuck',1],['mov',6],['quiet',1]]),
  sessRow({st:'mov',t:'Retry with jitter',w:'cl',age:'3m',kids:2}),
  sessRow({st:'mov',t:'Split the router module',w:'lo',age:'55s',kids:4,open:true,sel:true}),
  sessRow({st:'mov',t:'Explore',w:'running',age:'55s',ind:true}),sessRow({st:'quiet',t:'Plan',w:'done',age:'2m',ind:true}),
  sessRow({st:'mov',t:'Fix the import paths',w:'cl',age:'3m',ind:true,br:'claude/fix-import-paths',bw:170,un:true}),
  sessRow({st:'mov',t:'Port the router tests',w:'cl',age:'45s',ind:true,br:'claude/port-router-tests',bw:170}),
  fold('1 quiet · seen · newest 2d'),
  groupHead('acme/web',3,[['ask',1],['stuck',1],['mov',1]]),
  sessRow({st:'mov',t:'Announce the release flow',w:'cl',age:'15s'})];
 const c1=col(rows1,33,480);
 const nrows=rows1.length;assert.equal(nrows,19);
 const head=lhead({S,fleet,short:false,gap:8,noloc:false,layout:true,rows:`rows 1–${nrows} of ${nrows} · page 1 of 1`,src:'cloud 12s ago · age = last event'});
 page('12-lens-sessions',1440,900,line(S,'mid')+`<div class="stage">${head}<div class="lbody">${c1.html}${hostedPeek()}</div>${acts(KEYS.hosted)}</div>`);
}

// =====================================================================================
// 26-lens-sessions-1920: 2,015 sessions; two columns of 640 + peek 640; 40 lines per column.
const FLEET={total:2015,cl:1614,lo:401};
{
 const per=40;
 const N=18,rows1=[needHead('Needs you · 312 · oldest ≥ 2d'),...needs.slice(0,N).map(needRow),moreLine(`+${FB.total-N} more need you · oldest 3h`),fold('412 stale · no event for 14d or more',{cb:true})];
 const c1=col(rows1,per,640);
 // column 2: head, then rows; one title row is open with its 4 members
 const E=apiEntries,sel=E.find(e=>e.t=='Add the CSV import');
 const rows2=[groupHead('acme/api',rsum('api'),rc('api'))];let lines=1,i=0;const openE=E.find(e=>!e.single&&e.n==4);
 const openIdx=E.indexOf(openE);assert(openIdx>=0,'need a title row with n = 4');
 const pre=[];
 while(lines<per){const e=E[i++];assert(e,'ran out of rows');
  if(e===openE){const mem=[0,1,2,3].map(k=>{const mm=memberOf(e,k);return sessRow({st:k<e.rev?'rev':k<e.rev+e.mov?'mov':'quiet',t:mm.t.replace(/ \((\d)\)$/,(a,d)=>k==3?' (7)':a),br:mm.br,bw:200,w:e.w=='mix'?(k%2?'lo':'cl'):e.w,age:AGES[(k*3+4)%16],ind:true,un:k==1})});
   if(lines+1+mem.length>per)break;rows2.push(titleRow({...e,open:true}),...mem);lines+=1+mem.length;continue}
  rows2.push(e.single?sessRow({st:e.st,t:e.t,w:e.w,age:e.age,kids:e.kids,un:e.un}):titleRow({...e,sel:e===sel}));lines++}
 const c2=col(rows2,per,640);
 const rowsShown=rows1.length+rows2.length;
 const head=lhead({S:FB,fleet:FLEET,layout:true,rows:`rows 1–${rowsShown} of 388 · page 1 of 7`,src:'cloud 12s ago · age = last event'});
 assert(rowsShown*7>=388&&rowsShown*6<388+rowsShown);
 page('26-lens-sessions-1920',1920,1080,line(FB,'wide')+`<div class="stage">${head}<div class="lbody">${c1.html}${c2.html}${titlePeek(sel,{w:640,sw:150,bw:300})}</div>${acts(KEYS.title(12))}</div>`);
}

// =====================================================================================
// 63 / 64: 1024 x 768, one column of 640 + peek 384; 27 lines per column.
{
 const per=27,E=apiEntries;
 const budget=Math.max(3,Math.floor((per/2-3)/2));assert.equal(budget,5);
 const rows1=[needHead('Needs you · 312 · oldest ≥ 2d'),...needs.slice(0,budget).map((x,i)=>needRow({...x,sel:i==0})),moreLine(`+${FB.total-budget} more need you · oldest 3h`),fold('412 stale · no event for 14d or more',{cb:true})];
 let used=rows1.reduce((a,r)=>a+r.lines,0);assert(used<=Math.floor(per/2)+1,'needs-you takes more than half');
 rows1.push(groupHead('acme/api',rsum('api'),rc('api')));used++;
 const first=per-used;const p1=E.slice(0,first);
 const c1=col([...rows1,...seq(p1)],per,640);
 const r1n=rows1.length+p1.length;
 const S=FB;const common={S,fleet:FLEET,short:true,gap:10,noloc:true,layout:false};
 const pages16=1+Math.ceil((388-r1n)/(per-1));
 const head1=lhead({...common,rows:`rows 1–${r1n} of 388 · page 1 of ${pages16}`,src:''});
 page('63-lens-sessions-1024',1024,768,line(FB,'narrow')+`<div class="stage">${head1}<div class="lbody">${c1.html}${watchedPeek()}</div>${acts(KEYS.watched)}</div>`);
 // page 2: starts with the dim continued head; rows of the same group go on
 const p2=E.slice(first,first+per-1),selE=p2.find(e=>!e.single&&e.rev>0&&e.n>=7)||p2.find(e=>!e.single&&e.n>=6);
 const rows2=[contHead('acme/api'),...seq(p2).map((r,i)=>p2[i]===selE?titleRow({...p2[i],sel:true}):r)];
 const c2=col(rows2,per,640);
 const head2=lhead({...common,rows:`rows ${r1n+1}–${r1n+p2.length} of 388 · page 2 of ${pages16}`,src:''});
 page('64-lens-sessions-1024-page2',1024,768,line(FB,'narrow')+`<div class="stage">${head2}<div class="lbody">${c2.html}${titlePeek(selE,{w:384,sw:100,bw:112})}</div>${acts(KEYS.title(selE.n))}</div>`);
}

require('./render.cjs')({D,pages,statsFile:'stats.md'}).catch(e=>{console.error(e);process.exit(1)});
