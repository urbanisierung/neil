// Redesign round 4 mockups. node build.cjs  -> *.html + *.png (Playwright Chromium, deviceScaleFactor 1).
// Demo data only (data.cjs). Tokens and contrast: tokens.cjs. Every Line goes through data.check().
const fs=require('fs'),path=require('path');const D=__dirname;
const {css}=require('./tokens.cjs');const X=require('./data.cjs');const {items,F,B,A,Z,arrival,repos}=X;
const esc=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const m=c=>`<div class="m ${c}"></div>`,kbd=k=>`<kbd>${esc(k)}</kbd>`;
const kl=(k,l,off)=>`<span class="kl row${off?' off':''}">${kbd(k)}${l?`<span>${l}</span>`:''}</span>`;
const num=n=>n.toLocaleString('en-US');
const KM={ask:'ask',stuck:'stuck'};
const kt=k=>`<span class="kt row">${KM[k]?m(KM[k]):''}${k}</span>`;
const tl=ls=>ls.map(([c,t])=>`<div class="tl ${c}">${esc(t)||' '}</div>`).join('');
const pages={};
const page=(name,w,h,inner,o={})=>{pages[name]={w,h,zoom:o.zoom||1,html:`<!doctype html><html${o.light?' class="light"':''}><head><meta charset="utf-8"><title>${name}</title><style>:root{${css(0)};--mono:"JetBrains Mono","DejaVu Sans Mono",monospace}:root.light{${css(1)}}</style><link rel="stylesheet" href="stage.css"></head><body${o.zoom?` style="zoom:${o.zoom}"`:''}><div class="app" style="width:${w}px;height:${h}px">${inner}</div></body></html>`}};

// ---------- the Line. cls: wide | mid | narrow | compact
function line(S,mode,cls,o={}){
 const k=S.k,f=S.f,w=cls=='wide'||cls=='mid',other=k.pr+k.run+k.config;
 const tot=o.filter?`<span class="tot row fn">0 of ${S.total} waiting</span><span class="chip row fn">profile filter: Work</span>`
  :`<span class="tot row fn">${S.total} waiting${S.oldest?`<span>· oldest ${S.oldest}</span>`:''}</span>`;
 const kinds=cls=='compact'?`<span class="cnt row fn">${m('ask')}<b>${k.ask}</b></span><span class="cnt row fn">${m('stuck')}<b>${k.stuck}</b></span><span class="cnt row fn"><b>+${other}</b> other</span>`
  :`<span class="cnt row fn">${m('ask')}<b>${k.ask}</b>${w?' asks':''}</span><span class="cnt row fn">${m('stuck')}<b>${k.stuck}</b>${w?' stuck':''}</span><span class="cnt row fn">${kt('PR')}<b>${k.pr}</b></span><span class="cnt row fn">${kt('run')}<b>${k.run}</b></span><span class="cnt row fn">${kt('config')}<b>${k.config}</b></span>`;
 const fleet=cls=='compact'?'':`<div class="sep"></div><span class="cnt row fn">${m('mov')}<b>${num(f.mov)}</b>${w?' moving':''}</span><span class="cnt row fn">${m('rev')}<b>${num(f.rev)}</b>${w?' review':''}</span><span class="cnt row fn">${m('quiet')}<b>${num(f.quiet)}</b>${w?' quiet':''}</span>`;
 const prof=cls=='wide'?`<div class="sep"></div><span class="dim fn">${S.prof.map(p=>`${p[0]} <b style="color:var(--fg)">${p[1]}</b>`).join(' · ')}</span>`:'';
 const nn=cls=='wide'?2:cls=='mid'?1:0,nx=(o.next||S.next||[]).slice(0,nn),rest=S.total-(o.onstage===0?0:1)-nx.length;
 const next=nn&&nx.length?`<div class="sep"></div><span class="row grow nw" style="gap:8px"><span class="faint">next</span>${nx.map(i=>`${kt(i.kind)}<span class="dim">${esc(i.title)} · ${i.repo} · ${i.age}</span><span class="faint">›</span>`).join('')}<span class="faint">+${rest}</span></span>`:'<span class="grow"></span>';
 const usage=`<div class="pill row fn">5h <b>62%</b>${w?' <span class="faint">·</span> 7d <b>31%</b>':''}</div>`;
 return `<div class="line row"><span class="neilbtn row fn${o.open?' open':''}">Neil <span class="xs">▾</span></span><span class="mode row${mode=='Terminal'?' term':''}">${mode}</span><div class="sep"></div>${tot}${o.filter?'':kinds}${fleet}${prof}${next}${usage}</div>`}
const END=[['.','all actions'],[',','menu'],['Ctrl+P','find']];
const acts=(arr,note='',st='')=>`<div class="acts row" style="${st}">${arr.map(a=>kl(...a)).join('')}<span class="grow"></span>${note?`<span class="faint xs nw">${note}</span>`:''}</div>`;
const notice=h=>`<div class="notice row">${h}</div>`;

// ---------- session evidence
const tail1=[['f','~/acme/api  claude/rotate-auth-tokens  local  profile Work'],['u','> Rotate auth tokens: issue from the new table, keep reads working'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Read(Cargo.toml)'],['f','● Bash(git status -sb)  clean, 0 ahead'],['f','● Bash(cargo check -p auth)  ok  (baseline)'],['f','● Read(docs/auth.md)  96 lines'],['f','● Grep("fn issue" src/auth/)  3 matches in 2 files'],['f','● Read(src/auth/tokens.rs)  240 lines'],['u','Tokens are issued in one place and verified in two. The table has'],['u','no expiry index, which is why the nightly cleanup is slow.'],['f',''],['f','● Read(src/auth/mod.rs)  188 lines'],['f','● Grep("tokens" migrations/)  4 matches in 2 files'],['u','I will add a v2 table first, then switch issuance, then dual-read.'],['f',''],['f','● Plan: 1) tokens_v2 table  2) issue from v2  3) dual-read  4) backfill  5) cleanup'],['f','● Grep("legacy_tokens" src/)  9 matches in 4 files'],['f','● Write(migrations/0042_tokens_v2.sql)  +38'],['f','● Bash(sqlx migrate run --dry-run)  ok'],['f','● Edit(src/auth/issue.rs)  +64 -21'],['f','● Edit(src/auth/verify.rs)  +48 -17  (dual-read: new table, then legacy)'],['f','● Write(migrations/0043_backfill_tokens.sql)'],['f','● Bash(cargo test -p auth)  61 passed'],['f','● Bash(cargo clippy -p auth -- -D warnings)  clean'],['f','● Bash(gh pr checks 482)  5 of 5 passed'],['u','Every live token now reads from tokens_v2. The legacy table is only'],['u','touched by the dual-read fallback and has had no writes for 14 minutes.'],['f',''],['q','? Drop the legacy token table?  (y/n)']];
const tail1after=[...tail1.slice(8,30),['q','? Drop the legacy token table?  (y/n)  y'],['f','● Write(migrations/0044_drop_legacy_tokens.sql)  +6'],['f','● Bash(sqlx migrate run --dry-run)  ok'],['u','Dry run is clean. Running the drop on the dev database next.'],['f','● Bash(sqlx migrate run)  running…']];
const tail4=[['f','~/acme/web  claude/dark-mode  local  profile Work'],['u','> Add a dark mode that follows the system setting'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Read(package.json)'],['f','● Grep("#[0-9a-f]{6}" src/)  214 matches in 38 files'],['f','● Read(src/theme/provider.tsx)  61 lines'],['u','Colours come from tokens in most places. 38 files still have hex'],['u','values; 31 of them are charts and legends.'],['f',''],['f','● Plan: 1) dark token set  2) provider follows the system  3) replace hex  4) charts'],['f','● Bash(npm test -- theme)  40 passed  (baseline)'],['f','● Edit(src/components/Card.tsx)  +4 -4'],['f','● Edit(src/components/Table.tsx)  +9 -9'],['f','● Edit(src/components/Nav.tsx)  +6 -6'],['f','● Read(src/theme/tokens.ts)'],['f','● Write(src/theme/dark.ts)  +88'],['f','● Edit(src/theme/provider.tsx)  +31 -6'],['f','● Edit(src/theme/tokens.ts)  +64 -3'],['f','● Bash(npm test -- theme)  42 passed'],['f','● Edit(src/charts/palette.ts)  +22 -9'],['f','● Bash(npm test -- charts)  42 passed'],['f','● Read(src/charts/legend.tsx)'],['u','Cards, tables and nav are done on dark.'],['u','Charts still use hard coded greys, which fail contrast on the dark'],['u','background. There are three ways to fix the chart colours.'],['f',''],['q','? Which palette for the charts?'],['q','  1) Reuse the app dark tokens, desaturated 15%'],['q','  2) Dedicated chart palette, 8 hues'],['q','  3) Keep the light palette, add a dark outline']];
const IT={
 1:{it:items[0],why:'first: oldest ask',meta:'acme/api · local · Work · PR #482',tail:tail1,branch:'claude/rotate-auth-tokens',yn:true,nfiles:14,changed:[['src/auth/issue.rs',64,21],['src/auth/verify.rs',48,17],['migrations/0043_backfill_tokens.sql',92,0],['tests/auth/dual_read.rs',131,4],['migrations/0042_tokens_v2.sql',38,0]],
  recap:['Moved token issuance to the new <span class="mono sm">tokens_v2</span> table and added a dual-read path, so old tokens keep verifying while new ones are written in one place.','It stopped before the cleanup step because dropping the old table cannot be undone from the branch.'],
  facts:[['Checks','5 of 5 passed'],['Context','41%'],['Tokens','182k in / 24k out'],['Branch','12 commits ahead of main'],['Diff','<span class="add">+612</span> <span class="del">−238</span> · 14 files'],['PR','#482 · open · review not asked']]},
 4:{it:items[3],why:'ask · waited 19h × 4',meta:'acme/web · local · Work · PR #91',tail:tail4,branch:'claude/dark-mode',nfiles:9,changed:[['src/theme/dark.ts',88,0],['src/theme/tokens.ts',64,3],['src/theme/provider.tsx',31,6],['src/charts/palette.ts',22,9]],
  opts:['Reuse the app dark tokens, desaturated 15%','Dedicated chart palette, 8 hues','Keep the light palette, add a dark outline'],
  recap:['Added a dark token set and a theme provider that follows the system setting. Cards, tables and nav are done.','Charts still use hard coded greys, which fail contrast on the dark background.'],
  facts:[['Checks','4 of 4 passed'],['Context','58%'],['Tokens','96k in / 11k out'],['Branch','7 commits ahead of main'],['Diff','<span class="add">+186</span> <span class="del">−41</span> · 9 files'],['PR','#91 · draft']]}};
const opt=(k,t,sel)=>`<div class="opt row${sel?' sel':''}"><kbd>${k}</kbd><span class="grow nw">${t}</span>${sel?'<span class="acc sm fn">selected</span>':''}</div>`;
// the decision card. sel: undefined | index. Nothing is selected until a key selects it.
function decision(d,sel,o={}){
 const keys=d.yn?['y','n']:d.opts.map((_,i)=>String(i+1)),labels=d.yn?['Yes','No']:d.opts;
 const opts=d.yn?`<div class="row" style="gap:8px">${labels.map((t,i)=>`<div class="grow">${opt(keys[i],t,sel===i)}</div>`).join('')}</div>`:labels.map((t,i)=>opt(keys[i],t,sel===i)).join('');
 const will=sel===undefined?`<div class="will row"><span class="b" style="color:var(--fg)">Nothing selected.</span>${d.yn?kbd('y')+'<span>or</span>'+kbd('n'):kbd('1')+'<span>to</span>'+kbd(String(keys.length))}<span>selects. Nothing is sent yet.</span></div>`
  :`<div class="will row"><span>Will send</span><span class="b" style="color:var(--fg)">${keys[sel]} · ${o.short?labels[sel].slice(0,26)+(labels[sel].length>26?'…':''):labels[sel]}</span><span>to ${esc(d.it.title)}</span><span class="grow"></span>${kl('Enter','send')}${kl('Esc','clear')}</div>`;
 return `<div class="dec col"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Decision</span><span class="grow"></span><span class="xs faint">asked ${d.it.age} ago</span></div>
 <div class="qn">${esc(d.it.needs)}</div>${opts}${will}${o.noreply?'':`<div class="row">${kl('i','type a reply instead')}</div>`}</div>`}
const factsBlk=(d,n=6)=>`<div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Facts</span><span class="grow"></span><span class="faint xs row hk">1 of 3 · ${kbd(']')} more</span></div>${d.facts.slice(0,n).map(([k,v])=>`<div class="kv row"><span class="k">${k}</span><span class="nw">${v}</span></div>`).join('')}</div>`;
const changedBlk=d=>`<div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Changed</span><span class="grow"></span><span class="faint xs row hk">top ${d.changed.length} of ${d.nfiles} · ${kbd('Shift+O')} PR beside</span></div>${d.changed.map(([p,a,r])=>`<div class="kv row"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono fn">+${a}</span><span class="del xs mono fn" style="width:30px;text-align:right">−${r}</span></div>`).join('')}</div>`;
const recapBlk=(d,n=2)=>`<div class="blk col"><span class="cap">What it did</span>${d.recap.slice(0,n).map((t,i)=>`<div class="prose${i?' dim':''}">${t}</div>`).join('')}</div>`;
const tailBox=(d,lines,st='')=>`<div class="tailbox" style="${st}"><div class="tailhead row"><span class="cap">Session tail</span><span class="faint xs grow nw">${d.branch}</span><span class="faint xs row hk">live · ${kbd('/')} search</span></div><div class="tailbody term">${tl(lines||d.tail)}</div></div>`;
const head=(d,pos,o={})=>`<div class="phead row" style="${o.st||''}"><span class="pos fn">${pos}</span>${m('ask')}<span class="ttl fn">${esc(d.it.title)}</span><span class="dim sm nw">${o.meta||d.meta}</span><span class="grow"></span>${o.nowhy?'':`<span class="faint xs fn">${d.why}</span>`}</div>`;
const askActs=(d,sel,o={})=>{const sk=d.yn?[['y','yes'],['n','no']]:[['1–'+d.opts.length,'choose']];
 const all=[...sk,['Enter','send',sel===undefined],['i','reply'],['t','terminal'],['g','next'],['z','snooze'],['Shift+O','PR beside'],['f','follow up…'],['a','archive…']];
 const keep=Math.min(o.keep||all.length,all.length),drop=all.length-keep;return acts([...all.slice(0,keep),['.','all actions'+(drop?` (+${drop})`:'')],[',','menu'],...(o.nofind?[]:[['Ctrl+P','find']])],o.note||'',o.st)};
// up next + fleet (wide only)
const upnext=S=>`<div class="mid"><span class="cap">Up next</span>${items.slice(S.total==75?1:2,S.total==75?5:6).map(i=>`<div class="blk col" style="gap:4px"><div class="row" style="gap:8px">${kt(i.kind)}<span class="b nw grow">${esc(i.title)}</span><span class="faint xs fn">${i.age}</span></div><div class="dim sm nw">acme/${i.repo} · ${i.profile} · position ${i.pos}</div><div class="sm">${esc(i.needs)}</div></div>`).join('')}
 <div class="faint xs row hk">Read only. ${kbd('g')} puts the next item on the stage.</div><div class="grow"></div>
 <div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Fleet · 2,000 sessions</span><span class="grow"></span><span class="faint xs row hk">${kbd(',')} ${kbd('s')} sessions</span></div>
 <div class="kv row faint xs"><span class="grow">repository</span>${['need you','stuck','moving','review','quiet'].map(c=>`<span class="fn" style="width:52px;text-align:right">${c}</span>`).join('')}</div>
 ${Object.entries(repos).map(([r,v])=>`<div class="kv row"><span class="grow">acme/${r}</span>${[v.need,v.stuck,v.mov,v.rev,v.quiet].map(n=>`<span class="fn mono" style="width:52px;text-align:right">${n}</span>`).join('')}</div>`).join('')}
 <div class="kv row b"><span class="grow">all</span>${[S.k.ask,S.k.stuck,S.f.mov,S.f.rev,S.f.quiet].map(n=>`<span class="fn mono" style="width:52px;text-align:right">${num(n)}</span>`).join('')}</div>
 <div class="kv row faint xs" style="gap:12px">${[['ask','need you'],['stuck','stuck'],['mov','moving'],['rev','review'],['quiet','quiet']].map(([k,w])=>`<span class="row fn" style="gap:4px">${m(k)}${w}</span>`).join('')}</div></div></div>`;
// Triage on a session question. cls decides the layout.
function triage(S,d,pos,cls,o={}){
 const side=cls=='wide'?440:cls=='mid'?400:340;
 if(cls=='compact')return line(S,'Triage',cls,o)+`<div class="stage">${head(d,pos,{st:'height:36px;padding:0 12px',nowhy:true,meta:d.meta.split(' · ').slice(0,2).join(' · ')})}
  <div class="main" style="padding:10px 12px;gap:8px">${decision(d,o.sel,{short:true,noreply:o.h<600})}${o.h<600?'':recapBlk(d,1)}
  <div class="blk row" style="padding:0 12px;gap:14px;height:28px"><span class="cap">Facts</span>${d.facts.slice(0,3).map(([k,v])=>`<span class="sm nw"><span class="faint">${k}</span> ${v}</span>`).join('')}<span class="grow"></span><span class="faint xs fn row hk">${kbd(']')} more</span></div>
  ${tailBox(d)}</div>${askActs(d,o.sel,{keep:o.h<600?5:6,nofind:true,st:'padding:0 12px;gap:10px'})}</div>`;
 return line(S,'Triage',cls,o)+`<div class="stage">${head(d,pos)}<div class="body"><div class="main">${recapBlk(d)}${tailBox(d,o.tail)}</div>${cls=='wide'?upnext(S):''}
  <div class="side" style="width:${side}px">${factsBlk(d)}${d.changed&&cls!='narrow'?changedBlk(d):''}<div class="grow"></div>${decision(d,o.sel)}</div></div>${askActs(d,o.sel,{keep:cls=='narrow'?7:10})}${o.over||''}</div>`}

// ---------- 01, 02, 20: Triage
page('01-triage-ask-yesno',1440,900,triage(F,IT[1],'1 of 75','mid'));
page('02-triage-ask-options-selected',1440,900,triage(F,IT[4],'4 of 75','mid',{sel:1,next:items.slice(4,7)}));
page('20-triage-light',1440,900,triage(F,IT[4],'4 of 75','mid',{sel:1,next:items.slice(4,7)}),{light:true});
// ---------- 15, 17, 18, 19: sizes
page('15-triage-wide-1920',1920,1080,triage(F,IT[1],'1 of 75','wide'));
page('17-triage-narrow-1024',1024,768,triage(F,IT[1],'1 of 75','narrow'));
page('18-triage-compact-760',760,800,triage(F,IT[4],'4 of 75','compact',{h:800}));
page('19-triage-zoom200-1440',720,450,triage(F,IT[1],'1 of 75','compact',{h:450,sel:0}),{zoom:2});

// ---------- 03: Triage on a pull request
const pr=items.find(i=>i.kind=='PR');
const files=[['src/trace/mod.rs',84,0],['src/middleware/request_id.rs',41,12],['src/router/read.rs',18,9],['src/router/write.rs',2,15],['src/main.rs',6,3],['src/config/trace.rs',27,0],['tests/trace/propagation.rs',44,0],['tests/trace/headers.rs',31,0],['docs/tracing.md',13,0],['Cargo.toml',4,1]];
const sec=(cap,right,inner)=>`<div class="blk col" style="gap:2px;padding-bottom:4px"><div class="row" style="height:22px"><span class="cap">${cap}</span><span class="grow"></span>${right}</div>${inner}</div>`;
const frow=([p,a,d],i)=>`<div class="tr row${i?'':' first'}"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono" style="width:40px;text-align:right">+${a}</span><span class="del xs mono" style="width:36px;text-align:right">−${d}</span></div>`;
const diff=[[' ','@@ src/middleware/request_id.rs  41 added, 12 removed'],['-','-    let id = Uuid::new_v4();'],['+','+    let id = req.headers().get("x-request-id")'],['+','+        .and_then(|v| v.to_str().ok())'],['+','+        .map(str::to_owned)'],['+','+        .unwrap_or_else(|| Uuid::new_v4().to_string());'],[' ','     req.extensions_mut().insert(RequestId(id.clone()));'],['+','+    tracing::Span::current().record("trace_id", &id.as_str());']];
const checks=[['lint','12s'],['build','48s'],['unit tests','1m 31s'],['integration tests','2m 04s'],['docs check','9s']];
page('03-triage-pr',1440,900,line(F,'Triage','mid',{next:items.slice(pr.pos,pr.pos+3)})+`<div class="stage"><div class="phead kind row"><span class="kword row fn">PULL REQUEST</span><span class="pos fn">${pr.pos} of 75</span><span class="ttl fn">Add request tracing</span><span class="sm nw inf">acme/api · #471 · by mira-k · not yours · head 77b0d13</span><span class="grow"></span><span class="xs fn inf">waited 1d × 1 · answer keys are off</span></div>
<div class="body"><div class="main">
 ${sec('Description','',`<div class="prose" style="padding:2px 0">Adds a request id at the edge and propagates it through the read router so every log line and downstream call carries the same trace id.</div><div class="prose dim" style="padding-bottom:4px">Tracing is off by default behind <span class="mono sm">TRACE_ENABLED</span>. Includes propagation tests and a short docs page. No schema or migration changes.</div>`)}
 ${sec('Files','<span class="xs faint">10 of 23 · <span class="add mono">+412</span> <span class="del mono">−58</span></span>',`<div class="tbl">${files.map(frow).join('')}</div>`)}
 <div class="tailbox"><div class="tailhead row"><span class="cap">Diff</span><span class="faint xs grow nw">file 2 of 23 · src/middleware/request_id.rs</span><span class="faint xs row hk">${kbd('d')} whole diff</span></div><div class="tailbody term" style="justify-content:flex-start">${diff.map(([s,t])=>`<div class="tl ${s=='+'?'add':s=='-'?'del':''}">${esc(t)}</div>`).join('')}</div></div>
 <div class="foot row"><span>Evidence page 1 of 4</span><span>·</span>${kbd('PgDn')}<span>files 11–23, discussion, commits</span><span class="grow"></span><span>opened in diff: 2 of 23 files</span></div>
</div><div class="side">
 ${sec('Checks','<span class="xs ok">5 of 5 passed</span>',`<div class="tbl">${checks.map(([n,d],i)=>`<div class="tr row${i?'':' first'}"><span class="ok xs fn" style="width:44px">passed</span><span class="grow sm">${n}</span><span class="faint xs mono">${d}</span></div>`).join('')}</div>`)}
 <div class="blk col"><span class="cap">Review</span><div class="row sm" style="gap:8px"><span>Requested from you</span><span class="faint">1d ago</span></div><div class="row sm" style="gap:8px"><span class="dim">Approvals</span><span class="b">0</span><span class="faint">· 1 needed</span></div></div>
 <div class="blk col"><span class="cap">Policy</span><div class="row" style="gap:6px;flex-wrap:wrap"><span class="pillt row">tests added</span><span class="pillt row">no migrations</span><span class="pillt row">23 files</span></div></div>
 ${sec('Merge','',`<div class="tbl">${[['Base','main'],['Method','squash'],['Auto-merge','off'],['Conflicts','none']].map(([k,v],i)=>`<div class="tr row${i?'':' first'}"><span class="faint fn" style="width:80px">${k}</span><span>${v}</span></div>`).join('')}</div>`)}
 ${sec('Discussion','<span class="faint xs">2 comments</span>',`<div class="sm dim" style="padding-bottom:4px">mira-k, 1d ago: Should the id honour an incoming X-Request-Id header? I kept it.</div>`)}
 <div class="grow"></div>
 <div class="dec okc col"><div class="row" style="gap:8px"><span class="cap ok">Ready to approve</span><span class="grow"></span><span class="xs faint">pinned to 77b0d13</span></div>
 <div class="qn">Approve #471 by mira-k?</div><div class="sm dim">Checks 5 of 5 passed. No conflicts. Up to date with main. You opened 2 of 23 files.</div>
 <div class="will row">${kl('Shift+A','approve…')}<span>asks first, names the PR and the commit.</span></div></div>
</div></div>${acts([['Shift+A','approve…'],['d','diff'],['PgDn','more'],['f','start a session on it…'],['o','open on GitHub'],['g','next'],['z','snooze'],...END])}</div>`);

// ---------- 04, 05: mis-answer recovery
const it2={it:items[1],why:'first: oldest ask',meta:'acme/web · local · Work · PR #88',branch:'claude/bump-dependencies',yn:true,nfiles:2,changed:[['package.json',14,14],['pnpm-lock.yaml',82,82]],
 tail:[['f','~/acme/web  claude/bump-dependencies  local  profile Work'],['u','> Bump dependencies to the latest minor versions'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Read(package.json)'],['f','● Bash(git status -sb)  clean'],['f','● Bash(pnpm outdated)  23 packages'],['u','14 of the 23 have a newer minor version. 9 need a major bump and'],['u','are left alone, as asked.'],['f',''],['f','● Edit(package.json)  +14 -14'],['f','● Bash(pnpm install)  lockfile updated'],['f','● Bash(pnpm typecheck)  ok'],['f','● Bash(pnpm lint)  ok'],['f','● Bash(pnpm build)  ok  (41s)'],['f','● Bash(git commit -am "Bump minor versions")'],['f','● Bash(gh pr create --draft)  #88'],['f','● Bash(gh pr checks 88)  3 of 3 passed'],['f',''],['f','● Bash(pnpm up --latest)  14 updated'],['f','● Bash(pnpm test)  318 passed'],['f','● Bash(pnpm audit)  2 moderate'],['u','Two moderate advisories remain in transitive dependencies.'],['u','npm audit fix would change the lockfile for 6 packages.'],['f',''],['q','? Run npm audit fix?  (y/n)']],
 recap:['Updated 14 packages to their latest minor versions. All 318 tests pass.','Two moderate advisories remain; the fix changes the lockfile for 6 packages.'],
 facts:[['Checks','3 of 3 passed'],['Context','22%'],['Tokens','41k in / 6k out'],['Branch','2 commits ahead of main'],['Diff','<span class="add">+96</span> <span class="del">−96</span> · 2 files'],['PR','#88 · draft']]};
page('04-recovery-notice',1440,900,triage(B,it2,'1 of 74','mid',{over:notice(`<span class="ok b fn">sent</span><span class="nw grow"><b>y</b> to Rotate auth tokens · delivered</span>${kl('Esc','go back to it')}`)}));
const d1=IT[1];
page('05-recovery-back',1440,900,line(B,'Triage','mid',{next:items.slice(1,4)})+`<div class="stage"><div class="phead done row"><span class="kword row fn">HANDLED</span><span class="pos fn">answered 14s ago</span>${m('mov')}<span class="ttl fn">Rotate auth tokens</span><span class="sm nw ok">${d1.meta} · moving again</span><span class="grow"></span><span class="xs fn ok">not in the queue · ${B.total} still wait</span></div>
<div class="body"><div class="main">${recapBlk(d1)}${tailBox(d1,tail1after)}</div><div class="side">${factsBlk(d1)}${changedBlk(d1)}<div class="grow"></div>
 <div class="dec okc col"><div class="row" style="gap:8px"><span class="cap ok">You answered</span><span class="grow"></span><span class="xs faint">14s ago · delivered</span></div>
 <div class="qn">Drop the legacy token table?</div><div class="opt sel row"><kbd>y</kbd><span class="grow">Yes</span><span class="acc sm fn">sent</span></div><div class="opt row" style="color:var(--dim)"><kbd>n</kbd><span class="grow">No</span><span class="faint sm fn">not sent</span></div>
 <div class="will row"><span>An answer cannot be taken back. The session is working on it now.</span></div>
 <div class="row" style="gap:14px">${kl('i','reply to correct it')}${kl('t','terminal (stop it there)')}</div></div></div></div>
${acts([['i','reply'],['t','terminal'],['g','back to the queue'],['Shift+O','PR beside'],['f','follow up…'],...END],'answer keys are off: nothing waits here')}</div>`);

// ---------- 06, 07, 08: terminal focus and an arrival
const sh=[['f','~/acme/api  split-router-module'],['u','$ cargo test -p api router'],['f','   Compiling api v0.14.2 (/home/dev/acme/api)'],['f','    Finished test profile in 6.2s'],['f','running 44 tests'],['f','test router::read::tests::lists_with_cursor ... ok'],['f','test router::read::tests::search_paginates ... ok'],['f','test router::write::tests::create_returns_201 ... ok'],['f','test router::write::tests::rejects_stale_etag ... ok'],['f','test router::nested::mounts_under_prefix ... ok'],['f','test result: ok. 44 passed; 0 failed; finished in 1.84s'],['f',''],['u','$ git status -sb'],['f','## split-router-module...origin/split-router-module [ahead 2]'],['f',' M src/router/read.rs'],['f',' M tests/router/fixtures.rs'],['f',''],['u','$ git diff --stat'],['f',' src/router/read.rs        | 4 +++-'],['f',' tests/router/fixtures.rs  | 12 ++++++------'],['f',' 2 files changed, 9 insertions(+), 7 deletions(-)'],['f','']];
const prompt=t=>`<div class="row tl u" style="gap:0">$ ${esc(t)}<div class="cur"></div></div>`;
const chk3=[['passed','lint','12s'],['passed','build','51s'],['passed','unit tests','1m 18s'],['running','integration tests','2m'],['queued','docs check','']];
const f3=[['src/router/read.rs',148,0],['src/router/write.rs',131,0],['src/router/mod.rs',14,286],['tests/router/fixtures.rs',6,6]];
const prPane=(n,o={})=>`<div class="pane"><div class="pnh row"><span class="pn fn">${n}</span>${kt('PR')}<span class="b nw">Split the router module</span><span class="faint xs nw">#489 · draft · yours</span></div>
 <div class="col" style="flex:1;min-height:0;padding:12px 14px;gap:10px"><div class="row b" style="gap:8px;font-size:14px">${m('pend')}Checks running: 3 of 5 done</div>
 ${sec('Checks','',`<div class="tbl">${chk3.map(([s,n,d],i)=>`<div class="tr row${i?'':' first'}"><span class="${s=='passed'?'ok':'faint'} xs fn" style="width:50px">${s}</span><span class="grow sm">${n}</span><span class="faint xs mono">${d}</span></div>`).join('')}</div>`)}
 ${sec('Files','<span class="xs faint">4 files · <span class="add mono">+299</span> <span class="del mono">−292</span></span>',`<div class="tbl">${f3.map(frow).join('')}</div>`)}
 <div class="blk col"><span class="cap">Review</span><div class="sm dim">Not requested yet. It is a draft.</div></div>
 <div class="tailbox"><div class="tailhead row"><span class="cap">Diff</span><span class="faint xs grow nw">file 1 of 4 · src/router/read.rs</span><span class="faint xs row hk">${kbd('PgDn')} more</span></div><div class="tailbody term" style="justify-content:flex-start">${[[' ','@@ src/router/read.rs  148 added'],['+','+pub(crate) fn mount(router: Router) -> Router {'],['+','+    router'],['+','+        .route("/v1/items", get(list_items))'],['+','+        .route("/v1/items/:id", get(get_item))'],['+','+        .route("/v1/search", get(search))'],['+','+}'],[' ',''],['+','+async fn list_items(Query(q): Query<Cursor>) -> Result<Json<Page>> {'],['+','+    let page = store::list(q.after, q.limit.min(200)).await?;'],['+','+    Ok(Json(page))'],['+','+}']].map(([s,t])=>`<div class="tl ${s=='+'?'add':''}">${esc(t)}</div>`).join('')}</div></div></div>
 <div class="acts row" style="padding:0 10px;gap:12px">${[['d','diff'],['o','open on GitHub'],['Shift+M','auto-merge…'],...(o.short?[]:[['f','start a session on it…']]),['.','all actions']].map(a=>kl(...a)).join('')}</div></div>`;
const STRIP={
 idle:`<div class="strip row"><span class="nw">zsh 1 · ~/acme/api · 132 × 41 · live</span><span class="grow"></span><span class="nw">nothing new since 14:02</span></div>`,
 ask:(n=0,short)=>`<div class="strip ask row">${kt('ask')}<span class="b nw">${arrival.title}</span><span class="nw">${short?'':'acme/api · '}asked now</span>${n?`<span class="b fn">+${n} more</span>`:''}<span class="grow"></span>${kbd('Ctrl+Shift+Enter')}<span class="fn">${short?'answer':'answer here'}</span>${kbd('Ctrl+Shift+Z')}<span class="fn">later</span></div>`,
 open:`<div class="strip ask row">${kt('ask')}<span class="b nw">${arrival.title}</span><span class="nw">acme/api · open below · the terminal keeps running</span><span class="grow"></span>${kbd('Esc')}<span class="fn">back to the terminal</span></div>`,
 sent:`<div class="strip oks row"><span class="b fn">sent</span><span class="nw"><b>y</b> to ${arrival.title} · delivered · keys go to the terminal again</span><span class="grow"></span>${kbd('Ctrl+Shift+Space')}<span class="fn">menu</span></div>`};
const termPane=(n,strip,o={})=>`<div class="pane foc"><div class="pnh row"><span class="pn fn">${n}</span>${m('mov')}<span class="b nw">Split the router module</span><span class="faint xs nw">terminal · local</span></div>
 <div class="tabs row"><span class="tab row">agent</span><span class="tab on row">zsh 1</span><span class="tab row">zsh 2</span><span class="tab row">history</span></div>${strip}
 <div class="term col" style="flex:1;min-height:0;padding:8px 12px;justify-content:flex-end">${tl(sh)}${prompt(o.typed||'git commit -am "Fix fixture imp')}</div>
 <div class="acts row" style="padding:0 10px;gap:12px">${kl('Ctrl+Shift+T','leave terminal')}${kl('Ctrl+Shift+Space','menu')}${o.short?'':kl('Ctrl+Shift+C','copy')}</div>${o.over||''}</div>`;
const d9={it:{...arrival,age:'12s'},yn:true};
const inset=`<div class="inset" style="top:80px"><div class="pnh row" style="background:var(--bg)">${kt('ask')}<span class="b nw">${arrival.title}</span><span class="faint xs nw">acme/api · local · Work</span><span class="grow"></span><span class="faint xs fn row hk">same item, short pane · ${kbd('Space')} full pane</span></div>
 <div class="row" style="align-items:stretch;gap:12px;padding:10px 12px"><div class="term col grow" style="border:1px solid var(--bd);border-radius:6px;padding:6px 10px;justify-content:flex-end">${tl([['f','● Edit(src/errors/codes.rs)  +41 -8'],['f','● Bash(cargo test -p api errors)  27 passed'],['u','A bad cursor returns 400 today. The API guide says validation'],['u','errors are 422. Two clients match on 400.'],['f',''],['q','? Return 422 for a bad cursor?  (y/n)']])}</div>
 <div style="width:330px;flex:none">${decision({...d9,it:{...d9.it,needs:'Return 422 for a bad cursor?'}},undefined)}</div></div>
 <div class="acts row" style="padding:0 12px;gap:12px">${[['y','yes'],['n','no'],['Enter','send',1],['i','reply'],['z','snooze'],['Space','full pane'],['Esc','terminal']].map(a=>kl(...a)).join('')}</div></div>`;
page('06-terminal-arrival',1440,900,line(A,'Terminal','mid',{next:items.slice(0,1),onstage:0})+`<div class="panes">${termPane(1,STRIP.ask())}${prPane(2)}</div>`);
page('07-terminal-answer-here',1440,900,line(A,'Answer','mid',{next:items.slice(0,1),onstage:0})+`<div class="panes">${termPane(1,STRIP.open,{over:inset})}${prPane(2)}</div>`);
page('08-terminal-returned',1440,900,line(F,'Terminal','mid',{next:items.slice(0,1),onstage:0})+`<div class="panes">${termPane(1,STRIP.sent)}${prPane(2)}</div>`);

// ---------- 09: every state of the status strip
const cell=(lab,strip,note)=>`<div class="cell row"><span class="sm b fn" style="width:150px">${lab}</span><div style="width:700px;flex:none;border:1px solid var(--bd)">${strip.replace('border-bottom','x')}</div><span class="sm dim grow">${note}</span></div>`;
const K=k=>`<span class="kt row">${k}</span>`;
page('09-strip-states',1440,490,`<div class="lhead row"><span class="t">Status strip</span><span class="dim sm">26 px under the tab strip of every terminal pane. Always there, so the terminal grid never changes. One state at a time. It never shows a question.</span></div>
${cell('idle',STRIP.idle,'Terminal state. Keys go to the terminal.')}
${cell('scrolled back',`<div class="strip row"><span class="nw" style="color:var(--fg)">zsh 1 · scrolled back 240 lines</span><span class="grow"></span>${kbd('End')}<span>live</span></div>`,'Existing rule: answers are off while scrolled back.')}
${cell('new ask',STRIP.ask(),'Kind, title, repo, age. Two chords.')}
${cell('several new',STRIP.ask(2,true),'Oldest of the new first; +n counts the rest.')}
${cell('new stuck',`<div class="strip stk row">${kt('stuck')}<span class="b nw">Port retry queue</span><span class="nw">acme/web · CI failed</span><span class="grow"></span>${kbd('Ctrl+Shift+Enter')}<span class="fn">look here</span>${kbd('Ctrl+Shift+Z')}<span class="fn">later</span></div>`,'Hollow square and the word, yellow boundary.')}
${cell('Neil itself',`<div class="strip inf row">${K('Neil')}<span class="b nw">Slack needs a new token</span><span class="grow"></span>${kbd('Ctrl+Shift+Enter')}<span class="fn">look here</span>${kbd('Ctrl+Shift+Z')}<span class="fn">later</span></div>`,'Boxed word, blue boundary.')}
${cell('quiet arrivals',`<div class="strip row"><span class="nw">zsh 1 · ~/acme/api · 132 × 41 · live</span><span class="grow"></span><span class="nw" style="color:var(--dim)">since 14:02: +1 PR · +1 run</span></div>`,'PRs, runs and config changes do not take the strip.')}
${cell('put off',`<div class="strip row"><span class="nw">zsh 1 · ~/acme/api · 132 × 41 · live</span><span class="grow"></span>${m('ask')}<span class="nw" style="color:var(--dim)">2 put off · oldest 6m</span>${kbd('Ctrl+Shift+Enter')}<span class="fn">look</span></div>`,'After “later”. Stays until handled. Never comes back by itself.')}
${cell('open below',STRIP.open,'The short pane is open over the top rows.')}
${cell('sent, returned',STRIP.sent,'Until the next key reaches the terminal.')}
${cell('not sent',`<div class="strip ask row"><span class="b fn">not sent</span><span class="nw">${arrival.title} · the question changed · nothing was delivered</span><span class="grow"></span>${kbd('Ctrl+Shift+Enter')}<span class="fn">look again</span></div>`,'The short pane stays open with the reason.')}`);

// ---------- 10: menu, with an arrival
const mc=(h,rows)=>`<div class="mcol"><div class="cap row" style="height:24px">${h}</div>${rows.map(([k,l])=>`<div class="mi row">${kbd(k)}<span>${l}</span></div>`).join('')}</div>`;
const menu=`<div class="scrim"></div><div class="menu"><div class="row" style="gap:10px">${kbd(',')}<span class="faint sm">or</span>${kbd('Ctrl+Shift+Space')}<span class="b">menu</span><span class="grow"></span><span class="faint xs row hk">one key runs an entry · ${kbd('Esc')} close · nothing here sends, approves or deletes</span></div>
<div class="band row" style="background:var(--redbg);color:var(--redfg);border:2px solid var(--redbd)">${kt('ask').replace('class="kt row"','class="kt row" style="color:inherit;border-color:currentColor"')}<span class="b">${arrival.title}</span><span>acme/api · asked now</span><span class="grow"></span>${kl('Space','answer here')}${kl('z','later')}</div>
<div class="row" style="align-items:flex-start;gap:18px;border-top:1px solid var(--bd);padding-top:4px">
${mc('Go',[['q',`queue (${A.total})`],['s','sessions (2,000)'],['p',`pull requests (${A.k.pr} wait)`],['w','workflows'],['f','feed (3 new)'],['l','ledger'],['d','diary'],[',','settings']])}
${mc('Do',[['g','next item in the queue'],['k','new session…'],['r','resume session…'],['u','run workflow…'],['e','edit config with Claude…']])}
${mc('Panes',[['v','split right'],['o','related beside'],['c','close pane'],['1 2 3','go to pane'],['i','facts on / off']])}
${mc('Neil',[['P','profile…'],['t','theme'],['?','help'],['h','what can I do']])}</div>
<div class="faint xs row" style="border-top:1px solid var(--bd);padding-top:8px;gap:6px">Anything else: type its name (artifacts, notices, archive…). The first letter opens ${kbd('Ctrl+P')} find.</div></div>`;
page('10-menu-arrival',1440,900,line(A,'Menu','mid',{next:items.slice(0,1),onstage:0,open:true})+`<div class="panes">${termPane(1,STRIP.ask())}${prPane(2)}</div>${menu}`);

// ---------- 11: Queue lens, by rank, with the handled bucket
const c=(w,h,cls='')=>`<span class="c ${cls}" style="width:${w}px">${h}</span>`;
const qrow=(it,sel)=>`<div class="r1 row${sel?' sel':''}">${c(24,it.pos,'mono faint xs')}<span class="c row" style="width:74px">${kt(it.kind)}</span>${c(250,esc(it.title),'b')}${c(64,it.repo,'dim')}${c(280,esc(it.needs),'dim')}${c(70,it.profile,'faint xs')}${c(40,it.age,'faint xs')}<span class="c faint xs mono">${it.age} × ${it.wt}</span></div>`;
const handled=[['sent y','ask','Fix login form','web','2m ago','cannot be taken back'],['snoozed 1h','stuck','Harden cron runner','infra','9m ago','z again wakes it'],['approved','PR','Trim export job #440','api','31m ago','done on GitHub'],['skipped','ask','Tidy feature flags','web','40m ago','still in the queue: position 31'],['archived','ask','Audit CSV import','api','1h ago','a again restores it']];
const QN=24,qsel=items[3];
page('11-lens-queue',1440,900,line(F,'Queue','mid')+`<div class="stage"><div class="lhead row"><span class="t">Queue</span><span class="dim sm">${F.total} waiting · ${F.k.ask} asks · ${F.k.stuck} stuck · ${F.k.pr} PRs · ${F.k.run} runs · ${F.k.config} config · oldest ${F.oldest}</span><div class="flt row">/ filter</div><span class="grow"></span><span class="faint xs row hk">by rank (wait × weight) · ${kbd('s')} by age, by kind</span></div>
<div class="lbody"><div class="col grow" style="border-right:1px solid var(--bd)">
 <div class="sh row cap" style="gap:8px;padding-left:10px">${c(24,'#')}${c(74,'kind')}${c(250,'title')}${c(64,'repo')}${c(280,'what it needs')}${c(70,'profile')}${c(40,'wait')}<span class="c">why here</span></div>
 ${items.slice(0,QN).map(i=>qrow(i,i===qsel)).join('')}
 <div class="sh row faint xs">rows 1–${QN} of ${F.total} · ${kbd('PgDn')} next page</div><div class="grow"></div>
 <div class="bk row"><span class="cap">Handled</span><span class="faint xs">last 20 · not in the count · kept over a restart</span><span class="grow"></span><span class="faint xs row hk">${kbd('Enter')} opens one · ${kbd('Ctrl+Z')} takes back the newest</span></div>
 ${handled.map(([what,k,t,r,when,back])=>`<div class="r1 row">${c(98,what,'ok xs b')}<span class="c row" style="width:74px">${kt(k)}</span>${c(250,t)}${c(64,r,'dim')}${c(70,when,'faint xs')}<span class="c faint xs">${back}</span></div>`).join('')}
 <div class="sh row faint xs">15 more handled</div></div>
 <div class="peek" style="flex:none;width:400px">${(()=>{const d=IT[4];return `<div class="row" style="gap:8px">${kt('ask')}<span class="ttl nw">${d.it.title}</span></div><div class="dim sm">${d.meta} · asked ${d.it.age} ago · position ${d.it.pos}</div>
 <span class="cap">Question</span><div class="qn">${d.it.needs}</div>${d.opts.map((t,i)=>`<div class="sm row" style="gap:8px"><span class="mono faint">${i+1}</span><span>${t}</span></div>`).join('')}
 <div class="faint xs row hk">Read only. ${kbd('Enter')} puts it on the stage. Answers leave from there</div>${tailBox(d,d.tail.slice(-9))}${factsBlk(d,3)}`})()}</div></div>
${acts([['Enter','put on stage'],['Space','mark'],['z','snooze'],['m','mute'],['s','sort'],['/','filter'],['.','all actions'],[',','menu'],['Esc','back']])}</div>`);

// ---------- 12: Sessions lens, 3 columns + peek at 1440
const sname=X.name;const rowsOf=(r,v,M,R)=>{const o=[];const st=[['ask',v.need],['stuck',v.stuck],['mov',v.mov],['rev',v.rev],['quiet',v.quiet]];
 o.push(`<div class="sh row" style="border-top:1px solid var(--bd)"><span class="b fn">▾ acme/${r}</span><span class="grow"></span>${st.map(([k,n])=>`<span class="row fn faint xs" style="gap:4px">${m(k)}${n}</span>`).join('')}</div>`);
 o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${m('ask')} ${v.need} need you · ${m('stuck')} ${v.stuck} stuck — in the queue</div>`);
 for(let i=0;i<M;i++)o.push([m('mov'),i]);o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${v.mov-M} more moving</div>`);
 for(let i=0;i<R;i++)o.push([m('rev'),i+50]);o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${v.rev-R} more ready for review</div>`);
 o.push(`<div class="r1 row faint xs" style="padding-left:14px">▸ ${v.quiet} quiet · newest 14m</div>`);return o};
const ages=['now','4s','12s','31s','1m','2m','3m','5m','8m','11m','14m','17m','22m','25m','31m','40m','52m','1h','1h','2h','2h','3h','4h','5h'];
let first=true;const srow=x=>{if(typeof x=='string')return x;const [mk,i]=x;const sel=first;first=false;return `<div class="r1 row${sel?' sel':''}" style="padding-left:14px">${mk}<span class="grow nw${sel?' b':''}">${sel?'Split the router module':sname()}</span><span class="age">${i>=50?['1d','1d','2d','2d','3d'][i-50]:ages[i%24]}</span></div>`};
const flat=[...rowsOf('api',repos.api,24,5),...rowsOf('web',repos.web,23,5),...rowsOf('infra',repos.infra,22,5)];const PER=33;
require('assert').equal(flat.length,PER*3);
const shown=24+5+23+5+22+5;
const cols=[0,1,2].map(i=>`<div class="lcol">${flat.slice(i*PER,(i+1)*PER).map(srow).join('')}</div>`).join('');
const peekS=`<div class="peek"><div class="row" style="gap:8px">${m('mov')}<span class="ttl nw">Split the router module</span></div><div class="dim sm">acme/api · local · split-router-module · now</div>
 <div class="blk row" style="gap:8px"><span class="ok b fn">Working</span><span class="nw">running cargo test (44 tests)</span></div>
 <div class="tailbox"><div class="tailhead row"><span class="cap">Terminal tail</span><span class="grow"></span><span class="faint xs">live</span></div><div class="tailbody term">${tl(sh.slice(-18))}</div></div>
 <div class="blk col" style="gap:0;padding:8px 14px 2px"><span class="cap" style="height:22px">Facts</span>${[['Context','41%'],['Tokens','182k in / 24k out'],['PR','#489 · draft · checks 3 of 5']].map(([k,v])=>`<div class="kv row"><span class="k">${k}</span><span>${v}</span></div>`).join('')}</div></div>`;
page('12-lens-sessions',1440,900,line(F,'Sessions','mid')+`<div class="stage"><div class="lhead row"><span class="t">Sessions</span><span class="dim sm">2,000 sessions · ${F.k.ask} need you · ${F.k.stuck} stuck · ${F.f.mov} moving · ${F.f.rev} review · ${num(F.f.quiet)} quiet</span><div class="flt row">/ filter</div><span class="grow"></span><span class="faint xs row hk">${shown} shown as rows · ${num(2000-shown)} folded · page 1 of 2 · by repo · ${kbd('v')} layout</span></div>
<div class="lbody">${cols}${peekS}</div>
${acts([['Enter','open'],['t','terminal'],['Space','mark'],['a','archive…'],['z','snooze'],['h l','fold'],['/','filter'],['.','all actions'],[',','menu'],['Esc','back']])}</div>`);

// ---------- 13, 14: all clear, and a filter that hides the queue
const away=[['14:52','mov','Port the router tests opened PR #487','acme/api'],['14:31','mov','Workflow nightly-deps finished: 3 sessions started','workflow'],['14:18','rev','Add request tracing was merged by mira-k','acme/api #471'],['14:05','mov','Retry with jitter: checks running','acme/api #488'],['13:40','quiet','Schedule release-notes ran (ok)','schedule'],['13:22','quiet','Fix the import paths went quiet','acme/web']];
const clear=(S,o)=>line(S,o.filter?'Filtered':'Clear','mid',{...o,onstage:0})+`<div class="stage"><div class="body"><div class="main" style="padding:28px 28px 16px 32px;gap:16px">
 <div class="col" style="gap:6px"><div style="font-size:20px;font-weight:700">${o.filter?'Nothing in Work needs you.':'Nothing needs you.'}</div>
 ${o.filter?`<div class="dec warn row" style="gap:10px;padding:8px 12px">${m('ask')}<span class="b">14 items wait in Personal.</span><span class="dim">The profile filter hides them. Oldest 1d.</span><span class="grow"></span>${kl('Shift+P','profile…')}${kl('Ctrl+Shift+P','filter off')}</div>`:`<div class="dim" style="font-size:14px">${S.f.mov} sessions are moving. All sources checked 40s ago.</div>`}</div>
 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">While you were away</span><span class="grow"></span><span class="faint xs row hk">1h 12m · ${kbd(',')} ${kbd('f')} feed</span></div><div class="tbl">${away.map(([t,k,s,src])=>`<div class="mrow row"><span class="mono xs faint fn" style="width:44px">${t}</span>${m(k)}<span class="grow nw">${s}</span><span class="faint xs fn">${src}</span></div>`).join('')}</div></div>
 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">Moving now</span><span class="grow"></span><span class="faint xs">5 of ${o.filter?150:S.f.mov}</span></div><div class="tbl">${[['Split the router module','acme/api','Bash(cargo test -p api router)  44 passed','12s'],['Retry with jitter','acme/api','Bash(gh pr checks 488 --watch)','4s'],['Port the router tests','acme/api','Read(tests/router/fixtures.rs)','18s'],['Cache rate limiter','acme/web','Edit(src/limits/cache.ts)  +38 -12','21s'],['Tidy email templates','acme/infra','Write(templates/reset.mjml)  +64','40s']].map(([t,r,l,a])=>`<div class="mrow row">${m('mov')}<span class="b nw fn" style="width:190px">${t}</span><span class="faint xs nw fn" style="width:80px">${r}</span><span class="mono xs dim grow nw">${esc(l)}</span><span class="faint xs fn">${a}</span></div>`).join('')}</div></div>

 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">Ready for review</span><span class="grow"></span><span class="faint xs">6 of ${o.filter?220:S.f.rev} · not in the queue until a PR is open</span></div><div class="tbl">${[['Migrate release notes','acme/api','finished · 14 files changed · no PR yet','1d'],['Tidy rate limiter','acme/web','finished · tests pass · no PR yet','1d'],['Port image resizer','acme/infra','finished · 3 files changed','1d'],['Document feature flags','acme/api','finished · docs only','2d'],['Speed up email templates','acme/web','finished · benchmark attached','2d'],['Harden login form','acme/api','finished · 6 files changed','3d']].map(([t,r,l,a])=>`<div class="mrow row">${m('rev')}<span class="b nw fn" style="width:190px">${t}</span><span class="faint xs nw fn" style="width:80px">${r}</span><span class="dim grow nw sm">${l}</span><span class="faint xs fn">${a}</span></div>`).join('')}</div></div>
</div><div class="side" style="padding-top:28px"><span class="cap">Start</span>
 ${[['Ctrl+K','','New session…'],[',','s','Sessions'],[',','p','Pull requests'],[',','w','Workflows'],[',','q','Queue: what you handled']].map(([a,b,l])=>`<div class="big row">${kbd(a)}${b?kbd(b):''}<span class="grow">${l}</span></div>`).join('')}
 <div class="blk col" style="gap:10px;margin-top:6px"><span class="cap">Usage</span>${[['5h',62],['7d',31]].map(([l,p])=>`<div class="col" style="gap:6px"><div class="row sm"><span>${l}</span><span class="grow"></span><b>${p}%</b></div><div class="bar"><div style="width:${p}%"></div></div></div>`).join('')}<div class="faint xs">resets 22:52</div></div></div></div>
${acts([['Ctrl+K','new session…'],...END])}</div>`;
page('13-all-clear',1440,900,clear(Z,{}));
const W=X.check({total:14,oldest:'1d',k:{ask:9,stuck:5,pr:0,run:0,config:0},f:{mov:150,rev:220,quiet:1016},prof:[['Work',0],['Personal',14]],next:[]},1400);
page('14-filter-hides-queue',1440,900,clear(W,{filter:true}));

// ---------- 16: three panes at 1920
const qpane=`<div class="pane"><div class="pnh row"><span class="pn fn">3</span><span class="b nw">Queue</span><span class="faint xs nw">${F.total} waiting · oldest ${F.oldest}</span></div>
 <div class="col" style="flex:1;min-height:0">${items.slice(0,36).map((it,i)=>`<div class="r1 row${i?'':' sel'}"><span class="c mono faint xs" style="width:22px">${it.pos}</span><span class="c row" style="width:70px">${kt(it.kind)}</span><span class="grow nw${i?'':' b'}">${esc(it.title)}</span><span class="c dim" style="width:260px">${esc(it.needs)}</span><span class="age">${it.age}</span></div>`).join('')}<div class="sh row faint xs">rows 1–36 of ${F.total} · ${kbd('PgDn')}</div></div>
 <div class="acts row" style="padding:0 10px;gap:12px">${[['Enter','put on stage'],['z','snooze'],['/','filter'],['.','all actions']].map(a=>kl(...a)).join('')}</div></div>`;
page('16-focus-three-panes-1920',1920,1080,line(F,'Terminal','wide',{onstage:0,next:items.slice(0,3)})+`<div class="panes">${termPane(1,STRIP.idle,{short:true})}${prPane(2,{short:true})}${qpane}</div>`);

// ---------- write + render
(async()=>{const {chromium}=require('playwright');const b=await chromium.launch();const only=process.argv[2];
for(const [n,p] of Object.entries(pages)){if(only&&!n.includes(only))continue;fs.writeFileSync(path.join(D,n+'.html'),p.html);
 const pg=await b.newPage({viewport:{width:p.w*p.zoom,height:p.h*p.zoom},deviceScaleFactor:1});await pg.goto('file://'+path.join(D,n+'.html'));
 const stats=await pg.evaluate(()=>{let small=0,over=[];for(const e of document.querySelectorAll('.app *')){const s=getComputedStyle(e);if(e.childNodes.length&&[...e.childNodes].some(c=>c.nodeType==3&&c.textContent.trim())&&parseFloat(s.fontSize)<11)small++;}
  for(const e of document.querySelectorAll('.line,.acts,.phead,.strip,.pnh,.lhead')){if(e.scrollWidth>e.clientWidth+1)over.push(e.className+' '+e.scrollWidth+'>'+e.clientWidth)}
  return {nodes:document.querySelectorAll('.app *').length,small,over}});
 console.log(n,p.w+'x'+p.h,'nodes',stats.nodes,stats.small?'TEXT<11: '+stats.small:'',stats.over.length?'OVERFLOW '+stats.over.join(' | '):'');
 await pg.screenshot({path:path.join(D,n+'.png')});await pg.close()}
await b.close()})();
