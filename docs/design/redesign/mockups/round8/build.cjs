// Redesign round 8 mockups (pages 01-39, 61 and 62). node build.cjs [name-part]  -> *.html + *.png (Playwright Chromium, deviceScaleFactor 1),
// blitz/*.png (target/release/blitz-shot, dark), stats.md, counts.md, keys.md, unchanged.md. NO_BLITZ=1 skips Blitz.
// Demo data only (data.cjs). Tokens and contrast: tokens.cjs. Every printed count goes through n(); the build fails when two disagree.
const fs=require('fs'),path=require('path'),assert=require('assert');const D=__dirname;
const {css}=require('./tokens.cjs');const X=require('./data.cjs');const {items,F,B,A,Z,arrival,repos}=X;
const esc=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
const m=c=>`<div class="m ${c}"></div>`;
// every key cap that a page draws is recorded (kbd and kl); keys.md is written from the record and ALLOW checks it (round 6 §8).
const CHIPS=[];let PEND=[];const flushChips=name=>{PEND.forEach(([k,l])=>CHIPS.push({page:name,k,l}));PEND=[]};
const kbdRaw=k=>`<kbd>${esc(k)}</kbd>`,kbd=k=>{PEND.push([k,'']);return kbdRaw(k)};
const kl=(k,l,off)=>{PEND.push([k,String(l||'').replace(/<[^>]*>/g,'')]);return `<span class="kl row${off?' off':''}">${kbdRaw(k)}${l?`<span>${l}</span>`:''}</span>`};
const klg=(ks,l)=>{ks.forEach(k=>PEND.push([k,String(l)]));return `<span class="kl row">${ks.map(kbdRaw).join('')}<span>${l}</span></span>`};
const askw=v=>v==1?'ask':'asks';
const num=n=>n.toLocaleString('en-US');
const KM={ask:'ask',stuck:'stuck'};
const kt=k=>`<span class="kt row">${KM[k]?m(KM[k]):''}${k}</span>`;
const tl=ls=>ls.map(([c,t])=>`<div class="tl ${c}">${esc(t)||' '}</div>`).join('');
const pages={};let LOCK=false;
const page=(name,w,h,inner,o={})=>{regCheck(name);flushChips(name);assert(!/\b1\s*asks\b/.test(inner.replace(/<[^>]*>/g,'')),name+': "1 asks"');pages[name]={w,h,zoom:o.zoom||1,html:`<!doctype html><html${o.light?' class="light"':''}><head><meta charset="utf-8"><title>${name}</title><style>:root{${css(0)};--mono:"JetBrains Mono","DejaVu Sans Mono",monospace}:root.light{${css(1)}}</style><link rel="stylesheet" href="stage.css"></head><body${o.zoom?` style="zoom:${o.zoom}"`:''}><div class="app" style="width:${w}px;height:${h}px">${inner}</div></body></html>`}};

// ---------- count registry. Every count that a page prints goes through n(key,value).
// One key has one value on a page, and the sums must hold (regCheck). The build fails otherwise.
let REG={};const COUNTS={};
const n=(key,val)=>{if(key in REG)assert.strictEqual(REG[key],val,`count "${key}" is printed as ${REG[key]} and as ${val} on one page`);REG[key]=val;return typeof val=='number'?num(val):val};
function regCheck(name){const r=REG;REG={};const has=k=>k in r;
 if(has('total')&&['ask','stuck','pr','run','config'].every(has))assert.equal(r.ask+r.stuck+r.pr+r.run+r.config+(r.neil||0),r.total,name+': kinds != total');
 if(has('sessions')&&['ask','stuck','mov','rev','quiet'].every(has))assert.equal(r.ask+r.stuck+r.mov+r.rev+r.quiet,r.sessions,name+': states != sessions');
 if(has('rest'))assert.equal(r.rest,r.total-r.onstage-r.shown,name+': +n != total - on stage - shown');
 if(has('posm'))assert.equal(r.posm,r.total,name+': "n of m" != total');
 COUNTS[name]=r}
const P=(S,i)=>`${i} of ${n('posm',S.total)}`;

// ---------- the Line. cls: wide | mid | narrow | compact. o.onstage is required: 0 or 1 queue items on the stage.
function line(S,mode,cls,o={}){
 assert(o.onstage===0||o.onstage===1,'line(): say how many queue items are on the stage (0 or 1)');
 const k=S.k,f=S.f,w=cls=='wide'||cls=='mid',other=k.pr+k.run+k.config;
 const c=(key,v,mark,word)=>`<span class="cnt row fn${v?'':' zero'}">${mark}<b>${n(key,v)}</b>${word||''}</span>`;
 const tot=`<span class="tot row fn">${n('total',S.total)} waiting${S.oldest?`<span>· oldest ${S.oldest}</span>`:''}</span>${o.filter?`<span class="chip row fn">profile filter: Work · ${n('hidden',o.hidden)} hidden</span>`:''}${o.chip?`<span class="chip row fn">${o.chip}</span>`:''}`;
 const neil=k.neil?c('neil',k.neil,kt('Neil')):'';
 const kinds=cls=='compact'?neil+c('ask',k.ask,m('ask'))+c('stuck',k.stuck,m('stuck'))+((o.w||760)<700?`<span class="cnt row fn"><b>+${other}</b></span>`:`<span class="cnt row fn"><b>+${n('other',other)}</b>:<b>${n('pr',k.pr)}</b> PR <b>${n('run',k.run)}</b> run <b>${n('config',k.config)}</b> config</span>`)
  :neil+c('ask',k.ask,m('ask'),w?' '+askw(k.ask):'')+c('stuck',k.stuck,m('stuck'),w?' stuck':'')+c('pr',k.pr,kt('PR'))+c('run',k.run,kt('run'))+c('config',k.config,kt('config'));
 const fleet=cls=='compact'?'':`<div class="sep"></div>`+c('mov',f.mov,m('mov'),w?' moving':'')+c('rev',f.rev,m('rev'),w?' review':'')+c('quiet',f.quiet,m('quiet'),w?' quiet':'');
 const prof=cls=='wide'&&!o.filter?`<div class="sep"></div><span class="dim fn">${S.prof.map(p=>`${p[0]} <b style="color:var(--fg)">${p[1]}</b>`).join(' · ')}</span>`:'';
 const nn=cls=='wide'?2:cls=='mid'?1:0,nx=(o.next||S.next||[]).slice(0,nn),rest=S.total-o.onstage-nx.length;
 n('onstage',o.onstage);
 const next=nn&&nx.length?`<div class="sep"></div><span class="row grow nw" style="gap:8px"><span class="faint">next</span>${nx.map(i=>`${kt(i.kind)}<span class="dim">${esc(i.title)} · ${i.repo} · ${i.age}</span><span class="faint">›</span>`).join('')}<span class="faint">+${n('rest',rest)}</span></span>`:'<span class="grow"></span>';
 if(nn&&nx.length)n('shown',nx.length);
 const usage=`<div class="pill row fn">5h <b>62%</b>${w?' <span class="faint">·</span> 7d <b>31%</b>':''}</div>`;
 return `<div class="line row"><span class="neilbtn row fn${o.open?' open':''}">Neil <span class="xs">▾</span></span><span class="mode row${mode=='Terminal'?' term':''}">${mode}</span><div class="sep"></div>${tot}${kinds}${fleet}${prof}${next}${usage}</div>`}
const END=[['.','all actions'],[',','menu']];
const acts=(arr,note='',st='')=>`<div class="acts row" style="${st}">${arr.map(a=>Array.isArray(a[0])?klg(...a):kl(...a)).join('')}<span class="grow"></span>${note?`<span class="faint xs nw">${note}</span>`:''}</div>`;
const notice=h=>`<div class="notice row">${h}</div>`;

// ---------- session evidence
const tail1=[['f','~/acme/api  claude/rotate-auth-tokens  local  profile Work'],['u','> Rotate auth tokens: issue from the new table, keep reads working'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Read(Cargo.toml)'],['f','● Bash(git status -sb)  clean, 0 ahead'],['f','● Bash(cargo check -p auth)  ok  (baseline)'],['f','● Read(docs/auth.md)  96 lines'],['f','● Grep("fn issue" src/auth/)  3 matches in 2 files'],['f','● Read(src/auth/tokens.rs)  240 lines'],['u','Tokens are issued in one place and verified in two. The table has'],['u','no expiry index, which is why the nightly cleanup is slow.'],['f',''],['f','● Read(src/auth/mod.rs)  188 lines'],['f','● Grep("tokens" migrations/)  4 matches in 2 files'],['u','I will add a v2 table first, then switch issuance, then dual-read.'],['f',''],['f','● Plan: 1) tokens_v2 table  2) issue from v2  3) dual-read  4) backfill  5) cleanup'],['f','● Grep("legacy_tokens" src/)  9 matches in 4 files'],['f','● Write(migrations/0042_tokens_v2.sql)  +38'],['f','● Bash(sqlx migrate run --dry-run)  ok'],['f','● Edit(src/auth/issue.rs)  +64 -21'],['f','● Edit(src/auth/verify.rs)  +48 -17  (dual-read: new table, then legacy)'],['f','● Write(migrations/0043_backfill_tokens.sql)'],['f','● Bash(cargo test -p auth)  61 passed'],['f','● Bash(cargo clippy -p auth -- -D warnings)  clean'],['f','● Bash(gh pr checks 482)  5 of 5 passed'],['u','Every live token now reads from tokens_v2. The legacy table is only'],['u','touched by the dual-read fallback and has had no writes for 14 minutes.'],['f',''],['q','? Drop the legacy token table?  (y/n)']];
const tail1after=[...tail1.slice(8,30),['q','? Drop the legacy token table?  (y/n)  y'],['f','● Write(migrations/0044_drop_legacy_tokens.sql)  +6'],['f','● Bash(sqlx migrate run --dry-run)  ok'],['u','Dry run is clean. Running the drop on the dev database next.'],['f','● Bash(sqlx migrate run)  running…']];
const tail4=[['f','~/acme/web  claude/dark-mode  local  profile Work'],['u','> Add a dark mode that follows the system setting'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Read(package.json)'],['f','● Grep("#[0-9a-f]{6}" src/)  214 matches in 38 files'],['f','● Read(src/theme/provider.tsx)  61 lines'],['u','Colours come from tokens in most places. 38 files still have hex'],['u','values; 31 of them are charts and legends.'],['f',''],['f','● Plan: 1) dark token set  2) provider follows the system  3) replace hex  4) charts'],['f','● Bash(npm test -- theme)  40 passed  (baseline)'],['f','● Edit(src/components/Card.tsx)  +4 -4'],['f','● Edit(src/components/Table.tsx)  +9 -9'],['f','● Edit(src/components/Nav.tsx)  +6 -6'],['f','● Read(src/theme/tokens.ts)'],['f','● Write(src/theme/dark.ts)  +88'],['f','● Edit(src/theme/provider.tsx)  +31 -6'],['f','● Edit(src/theme/tokens.ts)  +64 -3'],['f','● Bash(npm test -- theme)  42 passed'],['f','● Edit(src/charts/palette.ts)  +22 -9'],['f','● Bash(npm test -- charts)  42 passed'],['f','● Read(src/charts/legend.tsx)'],['u','Cards, tables and nav are done on dark.'],['u','Charts still use hard coded greys, which fail contrast on the dark'],['u','background. There are three ways to fix the chart colours.'],['f',''],['q','? Which palette for the charts?'],['q','  1) Reuse the app dark tokens, desaturated 15%'],['q','  2) Dedicated chart palette, 8 hues'],['q','  3) Keep the light palette, add a dark outline']];
const IT={
 1:{it:items[0],why:'here because: oldest ask (2d)',meta:'acme/api · local · Work · PR #482',tail:tail1,branch:'claude/rotate-auth-tokens',yn:true,nfiles:14,changed:[['src/auth/issue.rs',64,21],['src/auth/verify.rs',48,17],['migrations/0043_backfill_tokens.sql',92,0],['tests/auth/dual_read.rs',131,4],['migrations/0042_tokens_v2.sql',38,0]],
  recap:['Moved token issuance to the new <span class="mono sm">tokens_v2</span> table and added a dual-read path, so old tokens keep verifying while new ones are written in one place.','It stopped before the cleanup step because dropping the old table cannot be undone from the branch.'],
  facts:[['Checks','5 of 5 passed'],['Context','41%'],['Tokens','182k in / 24k out'],['Branch','12 commits ahead of main'],['Diff','<span class="add">+612</span> <span class="del">−238</span> · 14 files'],['PR','#482 · open · review not asked']]},
 4:{it:items[3],why:'here because: ask, waited 19h (asks weigh 4×)',meta:'acme/web · local · Work · PR #91',tail:tail4,branch:'claude/dark-mode',nfiles:9,changed:[['src/theme/dark.ts',88,0],['src/theme/tokens.ts',64,3],['src/theme/provider.tsx',31,6],['src/charts/palette.ts',22,9]],
  opts:['Reuse the app dark tokens, desaturated 15%','Dedicated chart palette, 8 hues','Keep the light palette, add a dark outline'],
  recap:['Added a dark token set and a theme provider that follows the system setting. Cards, tables and nav are done.','Charts still use hard coded greys, which fail contrast on the dark background.'],
  facts:[['Checks','4 of 4 passed'],['Context','58%'],['Tokens','96k in / 11k out'],['Branch','7 commits ahead of main'],['Diff','<span class="add">+186</span> <span class="del">−41</span> · 9 files'],['PR','#91 · draft']]}};
const opt=(k,t,sel)=>`<div class="opt row${sel?' sel':''}">${LOCK?'':`<kbd>${k}</kbd>`}<span class="grow nw">${t}</span>${sel?'<span class="acc sm fn">selected</span>':''}</div>`;
// the decision card. sel: undefined | index. Nothing is selected until a key selects it.
// Up to 9 options are all shown (a digit reaches 9); nothing pages. o.qcut / o.optcut: cut in the view-model, at a word.
const cutw=(t,nn)=>t.length>nn?t.slice(0,nn-1).replace(/\s+\S*$/,'')+' …':t;
function decision(d,sel,o={}){
 const keys=d.yn?['y','n']:d.opts.map((_,i)=>String(i+1)),labels=d.yn?['Yes','No']:d.opts,many=!d.yn&&labels.length>5;
 const orow=(k,t,s)=>`<div class="opt row${s?' sel':''}"${many?' style="height:28px"':''}>${LOCK?'':`<kbd>${k}</kbd>`}<span class="grow nw">${esc(o.optcut?cutw(t,o.optcut):t)}</span>${s?'<span class="acc sm fn">selected</span>':''}</div>`;
 const opts=d.yn?`<div class="row" style="gap:8px">${labels.map((t,i)=>`<div class="grow">${opt(keys[i],t,sel===i)}</div>`).join('')}</div>`
  :labels.slice(0,9).map((t,i)=>orow(keys[i],t,sel===i)).join('')+(labels.length>9?`<div class="faint xs">${labels.length-9} more have no key. Name one in a reply.</div>`:'');
 const will=o.lock?`<div class="lock col" style="gap:6px"><div class="wrap">Keys are off. You typed <b class="mono">${esc(o.lock)}</b>. Nothing was sent.</div><div class="row">${kl('Esc','turn keys on')}</div></div>`
  :o.fail?`<div class="lock row" style="background:var(--redbg);border-color:var(--redbd);color:var(--redfg)"><span class="grow wrap"><b>Not sent</b> — ${o.fail} Nothing was delivered. Select again.</span></div>`
  :o.delay?`<div class="will row"><span>Sending</span><span class="b" style="color:var(--fg)">${keys[sel]} · ${esc(labels[sel])}</span><span>to ${esc(d.it.title)} at ${o.delay}</span><span class="grow"></span>${kl('Esc','cancel')}${kl('Enter','send now')}</div>`
  :sel===undefined?`<div class="will row"><span class="b" style="color:var(--fg)">Nothing selected.</span><span>Nothing is sent yet.</span></div>`
  :`<div class="will row"><span>Will send</span><span class="b wrap" style="color:var(--fg)">${keys[sel]} · ${esc(o.short?cutw(labels[sel],28):labels[sel])}</span><span>to ${esc(d.it.title)}</span><span class="grow"></span>${kl('Enter','send')}${kl('Esc','clear')}</div>`;
 const q=o.qcut?cutw(d.it.needs,o.qcut):d.it.needs;
 return `<div class="dec col"><div class="row" style="gap:8px">${m('ask')}<span class="cap red">Decision</span><span class="grow"></span><span class="xs faint">asked ${d.it.age} ago</span></div>
 <div class="qn">${esc(q)}</div>${q!==d.it.needs?`<div class="faint xs">Question cut at 3 lines. The full text is the end of the tail.</div>`:''}${o.lock?`<div class="col" style="gap:8px;opacity:.4">${opts}</div>`:opts}${will}${o.noreply||o.delay||o.lock?'':`<div class="row">${kl('i','reply')}</div>`}</div>`}
const factsBlk=(d,n=6)=>`<div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Facts</span><span class="grow"></span><span class="faint xs row hk">1 of 3${LOCK?'':` · ${kbd(']')} more`}</span></div>${d.facts.slice(0,n).map(([k,v])=>`<div class="kv row"><span class="k">${k}</span><span class="nw">${v}</span></div>`).join('')}</div>`;
const changedBlk=d=>`<div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Changed</span><span class="grow"></span><span class="faint xs row hk">top ${d.changed.length} of ${d.nfiles}${LOCK?'':` · ${kbd('Shift+O')} PR beside`}</span></div>${d.changed.map(([p,a,r])=>`<div class="kv row"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono fn">+${a}</span><span class="del xs mono fn" style="width:30px;text-align:right">−${r}</span></div>`).join('')}</div>`;
const recapBlk=(d,n=2)=>`<div class="blk col"><span class="cap">What it did</span>${d.recap.slice(0,n).map((t,i)=>`<div class="prose${i?' dim':''}">${t}</div>`).join('')}</div>`;
const tailBox=(d,lines,st='')=>`<div class="tailbox" style="${st}"><div class="tailhead row"><span class="cap">Session tail</span><span class="faint xs grow nw">${d.branch}</span><span class="faint xs row hk">live${LOCK?'':` · ${kbd('/')} search`}</span></div><div class="tailbody term">${tl(lines||d.tail)}</div></div>`;
const head=(d,pos,o={})=>`<div class="phead row" style="${o.st||''}"><span class="pos fn">${pos}</span>${m('ask')}<span class="ttl fn">${esc(d.it.title)}</span><span class="dim sm nw">${o.meta||d.meta}</span><span class="grow"></span>${o.nowhy?'':`<span class="faint xs fn">${d.why}</span>`}</div>`;
const askActs=(d,sel,o={})=>{const sk=d.yn?[['y','yes'],['n','no']]:[['1–'+d.opts.length,'choose']];
 if(o.lock)return acts([['Esc','unlock'],['Ctrl+Z','take back'],['Ctrl+Shift+Space','menu']],o.note||'',o.st);
 const all=[...sk,['Enter','send',sel===undefined],['i','reply'],['t','terminal view'],['Alt+Enter','type in it'],...(o.only?[]:[['Down','next']]),['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['Shift+O','PR beside'],['f','follow up…'],['a','archive…']];
 const keep=Math.min(o.keep||all.length,all.length),drop=all.length-keep;return acts([...all.slice(0,keep),['.','all actions'+(drop?` (+${drop})`:'')],[',','menu']],o.note||'',o.st)};
// up next + fleet (wide only)
const upnext=S=>`<div class="mid"><span class="cap">Up next</span>${items.slice(S.total==75?1:2,S.total==75?8:9).map(i=>`<div class="blk col" style="gap:4px"><div class="row" style="gap:8px">${kt(i.kind)}<span class="b nw grow">${esc(i.title)}</span><span class="faint xs fn">${i.age}</span></div><div class="dim sm nw">acme/${i.repo} · ${i.profile} · position ${i.pos}</div><div class="sm">${esc(i.needs)}</div></div>`).join('')}
 <div class="faint xs row hk">Read only. ${kbd('Down')} puts the next item on the stage.</div><div class="grow"></div>
 <div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Fleet · ${n('sessions',2000)} sessions</span><span class="grow"></span><span class="faint xs row hk">${kbd('Alt+S')} sessions</span></div>
 <div class="kv row faint xs"><span class="grow nw">repository</span>${['asks','stuck','moving','review','quiet'].map(c=>`<span class="fn" style="width:52px;text-align:right">${c}</span>`).join('')}</div>
 ${Object.entries(repos).map(([r,v])=>`<div class="kv row"><span class="grow">acme/${r}</span>${[v.need,v.stuck,v.mov,v.rev,v.quiet].map(x=>`<span class="fn mono" style="width:52px;text-align:right">${x}</span>`).join('')}</div>`).join('')}
 <div class="kv row b"><span class="grow">all</span>${[['ask',S.k.ask],['stuck',S.k.stuck],['mov',S.f.mov],['rev',S.f.rev],['quiet',S.f.quiet]].map(([k,v])=>`<span class="fn mono" style="width:52px;text-align:right">${n(k,v)}</span>`).join('')}</div>
 <div class="kv row faint xs" style="gap:12px">${[['ask','asks'],['stuck','stuck'],['mov','moving'],['rev','review'],['quiet','quiet']].map(([k,w])=>`<span class="row fn" style="gap:4px">${m(k)}${w}</span>`).join('')}</div></div></div>`;
// mid only: the next three items, read only, in the space between the facts and the decision
const nextBlk=(S,d)=>{const at=items.indexOf(d.it),nx=items.filter((x,i)=>i!=at&&!(S.total<75&&i==0)).slice(Math.max(0,at),Math.max(0,at)+5);return `<div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Up next</span><span class="grow"></span><span class="faint xs row hk">read only${LOCK?'':` · ${kbd('Down')} next`}</span></div>${nx.map(i=>`<div class="kv row"><span class="row fn" style="width:64px">${kt(i.kind)}</span><span class="grow nw">${esc(i.title)}</span><span class="faint xs fn">${i.repo} · ${i.age}</span></div>`).join('')}</div>`};
// the main column is wider than 900 px at mid and wide: Changed sits right of the recap (recap capped at 620 px of text).
const topRow=d=>`<div class="row pair" style="gap:12px;align-items:stretch;flex:none"><div class="col" style="flex:none;width:648px">${recapBlk(d)}</div><div class="col grow" style="min-width:0">${changedBlk(d)}</div></div>`;
// Triage on a session question. cls decides the layout.
function triage(S,d,pos,cls,o={}){LOCK=!!o.lock;try{return triage0(S,d,pos,cls,o)}finally{LOCK=false}}
function triage0(S,d,pos,cls,o={}){
 const side=cls=='wide'?440:cls=='mid'?400:340;
 if(cls=='compact')return line(S,'Triage',cls,{onstage:1,...o})+`<div class="stage">${head(d,pos,{st:'height:36px;padding:0 12px',nowhy:true,meta:d.meta.split(' · ').slice(0,2).join(' · ')})}
  <div class="main" style="padding:10px 12px;gap:8px">${decision(d,o.sel,{short:true,noreply:o.h<600})}${o.h<600?'':recapBlk(d,1)}
  <div class="blk row" style="padding:0 12px;gap:14px;height:28px"><span class="cap">Facts</span>${d.facts.slice(0,3).map(([k,v])=>`<span class="sm nw"><span class="faint">${k}</span> ${v}</span>`).join('')}<span class="grow"></span><span class="faint xs fn row hk">${kbd(']')} more</span></div>
  ${tailBox(d)}</div>${askActs(d,o.sel,{keep:5,nofind:true,st:'padding:0 12px;gap:10px'})}</div>`;
 return line(S,'Triage',cls,{onstage:1,...o})+`<div class="stage${o.lock?' locked':''}">${head(d,pos)}<div class="body"><div class="main">${cls=='narrow'||o.nochanged||!d.changed?recapBlk(d):topRow(d)}${tailBox(d,o.tail)}</div>${cls=='wide'?upnext(S):''}
  <div class="side" style="width:${side}px">${factsBlk(d,o.nfacts||6)}${cls=='mid'&&!o.nochanged&&S.total>1?nextBlk(S,d):''}<div class="grow"></div>${decision(d,o.sel,{lock:o.lock,fail:o.fail,delay:o.delay,qcut:o.qcut,optcut:o.optcut})}</div></div>${askActs(d,o.sel,{keep:o.keep||(cls=='narrow'?7:10),lock:o.lock,only:S.total==1,note:''})}${o.over||''}</div>`}

// ---------- 01, 02, 20: Triage
page('01-triage-ask-yesno',1440,900,triage(F,IT[1],P(F,1),'mid'));
page('02-triage-ask-options-selected',1440,900,triage(F,IT[4],P(F,4),'mid',{sel:1,next:items.slice(4,7)}));
page('20-triage-light',1440,900,triage(F,IT[4],P(F,4),'mid',{sel:1,next:items.slice(4,7)}),{light:true});
// ---------- 15, 17, 18, 19: sizes
const tail1pre=[['f','~/acme/api  claude/rotate-auth-tokens  local  profile Work'],['u','> /status'],['f','  model sonnet · context 12% · 3 files in memory'],['f',''],['f','● Bash(git fetch origin)  up to date'],['f','● Bash(git log --oneline -5)  5 commits'],['f','● Read(migrations/0041_sessions.sql)  52 lines'],['f','● Bash(sqlx migrate info)  41 applied, 0 pending'],['f','● Grep("expires_at" src/auth/)  11 matches in 5 files'],['u','The schema is at 41. Nothing is pending. Starting the task.'],['f','']];
page('15-triage-wide-1920',1920,1080,triage(F,IT[1],P(F,1),'wide',{tail:[...tail1pre,...tail1.slice(1)]}));
page('17-triage-narrow-1024',1024,768,triage(F,IT[1],P(F,1),'narrow'));
page('18-triage-compact-760',760,800,triage(F,IT[4],P(F,4),'compact',{h:800}));
page('19-triage-zoom200-1440',720,450,triage(F,IT[1],P(F,1),'compact',{h:450,sel:0}),{zoom:2});

// ---------- 03: Triage on a pull request
const pr=items.find(i=>i.kind=='PR');
const files=[['src/trace/mod.rs',84,0],['src/middleware/request_id.rs',41,12],['src/router/read.rs',18,9],['src/router/write.rs',2,15],['src/main.rs',6,3],['src/config/trace.rs',27,0],['tests/trace/propagation.rs',44,0],['tests/trace/headers.rs',31,0],['docs/tracing.md',13,0],['Cargo.toml',4,1]];
const sec=(cap,right,inner)=>`<div class="blk col" style="gap:2px;padding-bottom:4px"><div class="row" style="height:22px"><span class="cap">${cap}</span><span class="grow"></span>${right}</div>${inner}</div>`;
const frow=([p,a,d],i)=>`<div class="tr row${i?'':' first'}"><span class="mono xs dim grow nw">${p}</span><span class="add xs mono" style="width:40px;text-align:right">+${a}</span><span class="del xs mono" style="width:36px;text-align:right">−${d}</span></div>`;
const diff=[[' ','@@ src/middleware/request_id.rs  41 added, 12 removed'],['-','-    let id = Uuid::new_v4();'],['+','+    let id = req.headers().get("x-request-id")'],['+','+        .and_then(|v| v.to_str().ok())'],['+','+        .map(str::to_owned)'],['+','+        .unwrap_or_else(|| Uuid::new_v4().to_string());'],[' ','     req.extensions_mut().insert(RequestId(id.clone()));'],['+','+    tracing::Span::current().record("trace_id", &id.as_str());']];
const checks=[['lint','12s'],['build','48s'],['unit tests','1m 31s'],['integration tests','2m 04s'],['docs check','9s']];
const readyCard=()=>`<div class="dec okc col"><div class="row" style="gap:8px"><span class="cap ok">Ready to approve</span><span class="grow"></span><span class="xs faint">pinned to 77b0d13</span></div>
 <div class="qn">Approve #471 by mira-k?</div><div class="sm dim">Checks 5 of 5 passed. No conflicts. Up to date with main. You opened 2 of 23 files.</div>
 <div class="will row">${kl('Shift+A','approve…')}<span>asks first: names the PR and the commit. ${kbd('Ctrl+Enter')} then approves.</span></div></div>`;
const prPage=(o={})=>line(F,'Triage','mid',{onstage:1,next:items.slice(pr.pos,pr.pos+3)})+`<div class="stage"><div class="phead kind row"><span class="kword row fn">PULL REQUEST</span><span class="pos fn">${P(F,pr.pos)}</span><span class="ttl fn">Add request tracing</span><span class="sm nw dim">acme/api · #471 · by mira-k · not yours · head 77b0d13</span><span class="grow"></span><span class="xs fn faint">here because: PR, waited 1d (PRs weigh 1×) · answer keys are off</span></div>
<div class="body"><div class="main">
 ${sec('Description','',`<div class="prose" style="padding:2px 0">Adds a request id at the edge and propagates it through the read router so every log line and downstream call carries the same trace id.</div><div class="prose dim" style="padding-bottom:4px">Tracing is off by default behind <span class="mono sm">TRACE_ENABLED</span>. Includes propagation tests and a short docs page. No schema or migration changes.</div>`)}
 ${sec('Files','<span class="xs faint">10 of 23 · <span class="add mono">+412</span> <span class="del mono">−58</span></span>',`<div class="tbl">${files.map(frow).join('')}</div>`)}
 <div class="tailbox"><div class="tailhead row"><span class="cap">Diff</span><span class="faint xs grow nw">file 2 of 23 · src/middleware/request_id.rs</span><span class="faint xs row hk">${kbd('d')} whole diff</span></div><div class="tailbody term" style="justify-content:flex-start">${diff.map(([s,t])=>`<div class="tl ${s=='+'?'add':s=='-'?'del':''}">${esc(t)}</div>`).join('')}</div></div>
 <div class="foot row"><span>Evidence page 1 of 4</span><span>·</span>${kbd('PgDn')}<span>files 11–23, discussion, commits</span><span class="grow"></span><span>opened in diff: 2 of 23 files</span></div>
</div><div class="side">
 ${sec('Checks','<span class="xs ok">5 of 5 passed</span>',`<div class="tbl">${checks.map(([n,d],i)=>`<div class="tr row${i?'':' first'}"><span class="ok xs fn" style="width:44px">passed</span><span class="grow sm">${n}</span><span class="faint xs mono">${d}</span></div>`).join('')}</div>`)}
 <div class="blk col" style="gap:4px"><span class="cap">Review</span><div class="row sm" style="gap:8px"><span>Requested from you</span><span class="faint">1d ago</span><span class="dim">· Approvals</span><span class="b">0</span><span class="faint">of 1 needed</span></div><div class="row" style="gap:6px;flex-wrap:wrap"><span class="pillt row">tests added</span><span class="pillt row">no migrations</span><span class="pillt row">23 files</span></div></div>
 ${sec('Merge','',`<div class="tbl">${[['Base','main','Method','squash'],['Auto-merge','off','Conflicts','none']].map(([a,b,c2,d2],k)=>`<div class="tr row${k?'':' first'}"><span class="faint fn" style="width:84px">${a}</span><span class="fn" style="width:84px">${b}</span><span class="faint fn" style="width:70px">${c2}</span><span>${d2}</span></div>`).join('')}</div>`)}
 ${o.card?'':sec('Discussion','<span class="faint xs">5 comments</span>',`<div class="sm dim nw">mira-k, 1d: Honour an incoming X-Request-Id?</div><div class="sm dim nw">dev-sam, 1d: Yes, if it is a valid UUID.</div><div class="faint xs">3 more · ${kbd('PgDn')}</div>`)}
 <div class="grow"></div>
 ${o.card||readyCard()}
</div></div>${acts([['Shift+A','approve…'],['d','diff'],['PgDn','more'],['f','start a session on it…'],['o','open on GitHub'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],...END])}${o.over||''}</div>`;
page('03-triage-pr',1440,900,prPage());

// ---------- 04, 05: mis-answer recovery
const it2={it:items[1],why:'here because: oldest ask (1d)',meta:'acme/web · local · Work · PR #88',branch:'claude/bump-dependencies',yn:true,nfiles:2,changed:[['package.json',14,14],['pnpm-lock.yaml',82,82]],
 tail:[['f','~/acme/web  claude/bump-dependencies  local  profile Work'],['u','> Bump dependencies to the latest minor versions'],['f',''],['f','● Read(CLAUDE.md)'],['f','● Read(package.json)'],['f','● Bash(git status -sb)  clean'],['f','● Bash(pnpm outdated)  23 packages'],['u','14 of the 23 have a newer minor version. 9 need a major bump and'],['u','are left alone, as asked.'],['f',''],['f','● Edit(package.json)  +14 -14'],['f','● Bash(pnpm install)  lockfile updated'],['f','● Bash(pnpm typecheck)  ok'],['f','● Bash(pnpm lint)  ok'],['f','● Bash(pnpm build)  ok  (41s)'],['f','● Bash(git commit -am "Bump minor versions")'],['f','● Bash(gh pr create --draft)  #88'],['f','● Bash(gh pr checks 88)  3 of 3 passed'],['f',''],['f','● Bash(pnpm up --latest)  14 updated'],['f','● Bash(pnpm test)  318 passed'],['f','● Bash(pnpm audit)  2 moderate'],['u','Two moderate advisories remain in transitive dependencies.'],['u','npm audit fix would change the lockfile for 6 packages.'],['f',''],['q','? Run npm audit fix?  (y/n)']],
 recap:['Updated 14 packages to their latest minor versions. All 318 tests pass.','Two moderate advisories remain; the fix changes the lockfile for 6 packages.'],
 facts:[['Checks','3 of 3 passed'],['Context','22%'],['Tokens','41k in / 6k out'],['Branch','2 commits ahead of main'],['Diff','<span class="add">+96</span> <span class="del">−96</span> · 2 files'],['PR','#88 · draft']]};
page('04-recovery-notice',1440,900,triage(B,it2,P(B,1),'mid',{over:notice(`<span class="ok b fn">sent</span><span class="nw grow"><b>y</b> to Rotate auth tokens · delivered</span>${kl('Esc','go back to it')}`)}));
const d1=IT[1];
page('05-recovery-back',1440,900,line(B,'Triage','mid',{onstage:0,next:items.slice(1,4)})+`<div class="stage"><div class="phead done row"><span class="kword row fn">HANDLED</span><span class="pos fn">answered 14s ago</span>${m('mov')}<span class="ttl fn">Rotate auth tokens</span><span class="sm nw ok">${d1.meta} · moving again</span><span class="grow"></span><span class="xs fn ok">not in the queue · ${n('total',B.total)} still wait</span></div>
<div class="body"><div class="main">${topRow(d1)}${tailBox(d1,tail1after)}</div><div class="side">${factsBlk(d1)}<div class="grow"></div>
 <div class="dec okc col"><div class="row" style="gap:8px"><span class="cap ok">You answered</span><span class="grow"></span><span class="xs faint">14s ago · delivered</span></div>
 <div class="qn">Drop the legacy token table?</div><div class="opt sel row"><kbd>y</kbd><span class="grow">Yes</span><span class="acc sm fn">sent</span></div><div class="opt row" style="color:var(--dim)"><kbd>n</kbd><span class="grow">No</span><span class="faint sm fn">not sent</span></div>
 <div class="will row"><span>An answer cannot be taken back. The session is working on it now.</span></div>
 <div class="row" style="gap:14px">${kl('i','reply to correct it')}${kl('t','terminal view (stop it there)')}</div></div></div></div>
${acts([['i','reply'],['t','terminal view'],['Alt+Enter','type in it'],['Down','back to the queue'],['Shift+O','PR beside'],['f','follow up…'],...END],'answer keys are off: nothing waits here')}</div>`);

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
 <div class="acts row" style="padding:0 10px;gap:12px">${[['d','diff'],['o','open on GitHub'],['Shift+M','auto-merge…'],...(o.short?[]:[['f','start a session on it…']]),['.','all actions'],[',','menu']].map(a=>kl(...a)).join('')}</div></div>`;
const STRIP={
 get idle(){return `<div class="strip row"><span class="nw">zsh 1 · ~/acme/api · 132 × 41 · live</span><span class="grow"></span><span class="nw">nothing new since 14:02</span></div>`},
 ask:(n=0,short)=>`<div class="strip ask row">${kt('ask')}<span class="b nw">${arrival.title}</span><span class="nw">${short?'':'acme/api · '}asked now</span>${n?`<span class="b fn">+${n} more</span>`:''}<span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span>${kbd('Ctrl+Shift+N')}<span class="fn">not now</span></div>`,
 get open(){return `<div class="strip ask row">${kt('ask')}<span class="b nw">${arrival.title}</span><span class="nw">acme/api · open below · the terminal keeps running</span><span class="grow"></span>${kbd('Esc')}<span class="fn">back to the terminal</span></div>`},
 get sent(){return `<div class="strip oks row"><span class="b fn">sent</span><span class="nw"><b>y</b> to ${arrival.title} · delivered · you are back in the terminal</span><span class="grow"></span>${kbd('Ctrl+Shift+Space')}<span class="fn">menu</span></div>`}};
const termPane=(n,strip,o={})=>`<div class="pane foc"><div class="pnh row"><span class="pn fn">${n}</span>${m('mov')}<span class="b nw">Split the router module</span><span class="faint xs nw">terminal · local</span></div>
 <div class="tabs row"><span class="tab row">agent</span><span class="tab on row">zsh 1</span><span class="tab row">zsh 2</span><span class="tab row">history</span></div>${strip}
 <div class="term col" style="flex:1;min-height:0;padding:8px 12px;justify-content:flex-end">${tl(sh)}${prompt(o.typed||'git commit -am "Fix fixture imp')}</div>
 <div class="acts row" style="padding:0 10px;gap:12px">${kl('Ctrl+Shift+T','leave terminal')}${kl('Ctrl+Shift+Space','menu')}${o.short?'':kl('Ctrl+Shift+C','copy')}</div>${o.over||''}</div>`;
const d9={it:{...arrival,age:'12s',needs:'Return 422 for a bad cursor?'},yn:true};
const itail=[['f','● Edit(src/errors/codes.rs)  +41 -8'],['f','● Bash(cargo test -p api errors)  27 passed'],['u','A bad cursor returns 400 today. The API guide says validation'],['u','errors are 422. Two clients match on 400.'],['f',''],['q','? Return 422 for a bad cursor?  (y/n)']];
const itailN=[['u','A bad cursor returns 400 today. The guide says 422.'],['f',''],['q','? Return 422 for a bad cursor?  (y/n)']];
// The short pane. st: undefined | 'sent'. o.narrow: the pane is under 560 px, so the card is stacked under 3 tail lines.
// After a send it stays, with "sent", until Esc. Neil never puts the keys back into a terminal by itself.
function inset(st,o={}){
 const sent=st=='sent';
 const card=sent?`<div class="dec okc col"><div class="row" style="gap:8px"><span class="cap ok">Sent</span><span class="grow"></span><span class="xs faint">delivered 2s ago</span></div><div class="qn">Return 422 for a bad cursor?</div><div class="opt sel row"><kbd>y</kbd><span class="grow">Yes</span><span class="acc sm fn">sent</span></div><div class="will row"><span class="wrap">Nothing moves until you press a key.</span></div><div class="row">${kl('Esc','back to the terminal')}</div></div>`
  :decision(d9,o.sel,{noreply:o.narrow,short:o.narrow});
 const keys=sent?[['Esc','back to the terminal'],['i','reply to correct it']]
  :o.narrow?[['y','yes'],['n','no'],['Enter','send',o.sel===undefined],['Esc','terminal'],['.','all actions (+3)']]
  :[['y','yes'],['n','no'],['Enter','send',o.sel===undefined],['i','reply'],['Shift+Down','snooze'],['Ctrl+Shift+L','full pane'],['Esc','terminal']];
 const head=`<div class="pnh row" style="background:var(--bg)">${kt('ask')}<span class="b nw">${arrival.title}</span><span class="faint xs nw">${o.narrow?'':'acme/api · local · Work '}· ${d9.it.age}</span><span class="grow"></span>${o.narrow?'':`<span class="faint xs fn row hk">same item, short pane · ${kbd('Ctrl+Shift+L')} full pane</span>`}</div>`;
 const tailc=ls=>`<div class="term col${o.narrow?'':' grow'}" style="border:1px solid var(--bd);border-radius:6px;padding:6px 10px;justify-content:flex-end">${tl(ls)}</div>`;
 const body=o.narrow?`<div class="col" style="gap:8px;padding:8px 10px">${tailc(itailN)}${card}</div>`
  :`<div class="row" style="align-items:stretch;gap:12px;padding:10px 12px">${tailc(itail)}<div style="width:330px;flex:none">${card}</div></div>`;
 return `<div class="inset" style="top:80px">${head}${body}<div class="acts row" style="padding:0 ${o.narrow?10:12}px;gap:12px">${keys.map(a=>kl(...a)).join('')}</div></div>`}
page('06-terminal-arrival',1440,900,line(A,'Terminal','mid',{next:items.slice(0,1),onstage:0})+`<div class="panes">${termPane(1,STRIP.ask())}${prPane(2)}</div>`);
page('07-terminal-answer-here',1440,900,line(A,'Answer','mid',{next:items.slice(0,1),onstage:1})+`<div class="panes">${termPane(1,STRIP.open,{over:inset()})}${prPane(2)}</div>`);
page('08-terminal-returned',1440,900,line(F,'Terminal','mid',{next:items.slice(0,1),onstage:0})+`<div class="panes">${termPane(1,STRIP.sent)}${prPane(2)}</div>`);

// ---------- 09: every state of the status strip
const cell=(lab,strip,note)=>`<div class="cell row"><span class="sm b" style="width:200px;flex:none;line-height:1.2">${lab}</span><div style="width:700px;flex:none;border:1px solid var(--bd)">${strip.replace('border-bottom','x')}</div><span class="sm dim grow">${note}</span></div>`;
const K=k=>`<span class="kt row">${k}</span>`;
page('09-strip-states',1440,650,`<div class="lhead row"><span class="t">Status strip</span><span class="dim sm">26 px under the head of every session pane in Focus. Always there, so the terminal grid never changes. One state at a time. It never shows a question.</span></div>
${cell('idle',STRIP.idle,'Terminal state. Keys go to the terminal.')}
${cell('scrolled back',`<div class="strip row"><span class="nw" style="color:var(--fg)">zsh 1 · scrolled back 240 lines · answers are off</span></div>`,'In terminal focus End goes to the terminal. No chip.')}
${cell('scrolled back, terminal view (keys with Neil)',`<div class="strip row"><span class="nw" style="color:var(--fg)">zsh 1 · scrolled back 240 lines · answers are off</span><span class="grow"></span>${kbd('End')}<span>to the end</span></div>`,'After t the keys are Neil\'s, so End is bound and drawn.')}
${cell('new ask',STRIP.ask(),'Kind, title, repo, age. Two chords.')}
${cell('several new',STRIP.ask(2,true),'Oldest of the new first; +n counts the rest.')}
${cell('changed',`<div class="strip ask row">${kt('ask')}<span class="b nw">Bump dependencies</span><span class="nw">changed: ${arrival.title} was answered elsewhere</span><span class="grow"></span><span class="fn" style="opacity:.55">chords are off for a moment</span></div>`,'The named item changed by itself. Both chords are held 0.8 s; the pane then opens with a note.')}
${cell('new stuck',`<div class="strip stk row">${kt('stuck')}<span class="b nw">Port retry queue</span><span class="nw">acme/web · CI failed</span><span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span>${kbd('Ctrl+Shift+N')}<span class="fn">not now</span></div>`,'Hollow square and the word, yellow boundary.')}
${cell('Neil itself',`<div class="strip inf row">${K('Neil')}<span class="b nw">Slack needs a new token</span><span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span>${kbd('Ctrl+Shift+N')}<span class="fn">not now</span></div>`,'Boxed word, neutral boundary. Blue means focus only.')}
${cell('quiet arrivals',`<div class="strip row"><span class="nw">zsh 1 · ~/acme/api · 132 × 41 · live</span><span class="grow"></span><span class="nw" style="color:var(--dim)">since 14:02: +1 PR · +1 run</span></div>`,'PRs, runs and config changes do not take the strip.')}
${cell('put off',`<div class="strip row"><span class="nw" style="color:var(--dim)">2 put off · oldest:</span>${kt('ask')}<span class="b nw">${arrival.title}</span><span class="nw" style="color:var(--dim)">· 6m</span><span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span>${kbd('Ctrl+Shift+N')}<span class="fn">not now</span></div>`,'After “not now”. Stays until handled. Never comes back by itself.')}
${cell('open below',STRIP.open,'The short pane is open over the top rows.')}
${cell('sent, shown below',`<div class="strip oks row"><span class="b fn">sent</span><span class="nw"><b>y</b> to ${arrival.title} · delivered · shown below</span><span class="grow"></span>${kbd('Esc')}<span class="fn">back to the terminal</span></div>`,'The short pane stays until Esc. Neil never gives the keys back to a terminal by itself.')}
${cell('sent, returned',STRIP.sent,'After Esc. Until the next key reaches the terminal.')}
${cell('not sent',`<div class="strip ask row"><span class="b fn">not sent</span><span class="nw">${arrival.title} · the question changed · nothing was delivered</span><span class="grow"></span>${kbd('Ctrl+Shift+L')}<span class="fn">look</span></div>`,'The short pane stays open with the reason.')}
${cell('commit chord in a terminal',`<div class="strip stk row"><span class="b fn">not sent</span><span class="nw">Ctrl+Enter is Neil's commit key · you are in a terminal</span><span class="grow"></span>${kbd('Ctrl+Shift+T')}<span class="fn">leave</span></div>`,'In a terminal only the reserved Ctrl+Shift chords are Neil\'s. Leave it first.')}`);

// ---------- 10: the menu is the find field with a map. Every key on the map is a chord that means the same
// with the panel closed. A plain letter typed here is text for the field. So no key has a second meaning after `,`.
const mc=(h,rows)=>`<div class="mcol"><div class="cap row" style="height:24px">${h}</div>${rows.map(([k,l])=>`<div class="mi row">${kbd(k)}<span>${l}</span></div>`).join('')}</div>`;
const menu=(S,band)=>`<div class="scrim"></div><div class="menu"><div class="row" style="gap:10px"><div class="fld row grow"><span class="faint">,</span><div class="caret"></div><span class="faint">type to find a session, a pull request or a command</span></div><span class="faint xs row hk fn">${kbd('Esc')} close · nothing here sends, approves or deletes</span></div>
${band?`<div class="band row" style="background:var(--redbg);color:var(--redfg);border:2px solid var(--redbd)">${kt('ask').replace('class="kt row"','class="kt row" style="color:inherit;border-color:currentColor"')}<span class="b">${arrival.title}</span><span>acme/api · asked now</span><span class="grow"></span>${kl('Ctrl+Shift+L','look')}${kl('Ctrl+Shift+N','not now')}</div>`:''}
<div class="row" style="align-items:flex-start;gap:18px;border-top:1px solid var(--bd);padding-top:4px">
${mc('Go',[['Alt+G',`queue (${n('total',S.total)})`],['Alt+S',`sessions (${n('sessions',2000)})`],['Alt+R',`pull requests (${n('pr',S.k.pr)} wait)`],['Alt+O','workflows'],['Alt+F','feed (3 new)'],['Alt+L','ledger'],['Alt+D','diary'],['Ctrl+,','settings']])}
${mc('Panes',[['Alt+V','split right'],['Alt+C','close pane'],['Alt+B','facts column'],['Tab','next pane']])}
${mc('Neil',[['Ctrl+K','new session…'],['Ctrl+T','theme'],['Ctrl+Shift+P','profile filter off'],['Ctrl+=','zoom in'],['F1','help']])}
<div class="mcol"><div class="cap row" style="height:24px">Or type a name</div>${['resume session…','run workflow…','edit config with Claude…','profile…','notices','artifacts','what can I do'].map(t=>`<div class="mi row"><span>${t}</span></div>`).join('')}</div></div>
<div class="faint xs row" style="border-top:1px solid var(--bd);padding-top:8px;gap:6px">These keys work with the panel closed too. A letter typed here is text. ${kbd('Enter')} opens the first match</div></div>`;
page('10-menu-arrival',1440,900,line(A,'Menu','mid',{next:items.slice(0,1),onstage:0,open:true})+`<div class="panes">${termPane(1,STRIP.ask())}${prPane(2)}</div>${menu(A,true)}`);

// ---------- 11: Queue lens, by rank, with the handled bucket. Also drawn compact (760 and zoom 200 %).
const c=(w,h,cls='')=>`<span class="c ${cls}" style="width:${w}px">${h}</span>`;
const why=it=>`${it.kind}, waited ${it.age}, weight ${it.wt}×`;
const lastq=items[F.total-1];
const handled=[['sent y','ask','Fix login form','web','2m ago','cannot be taken back · Enter opens it'],['snoozed 1h','stuck','Harden cron runner','infra','9m ago','wakes by itself'],['approved','PR','Trim export job #440','api','31m ago','done on GitHub'],['skipped',lastq.kind,lastq.title,lastq.repo,'40m ago',`still waits and counts: now last, position ${F.total}`],['archived','ask','Audit CSV import','api','1h ago','Ctrl+Z restores it']];
function queueLens(w,h,cls,o={}){const compact=cls=='compact',S=F;
 const qrow=(it,sel)=>compact?`<div class="r1 row${sel?' sel':''}">${c(24,it.pos,'mono faint xs')}<span class="c row" style="width:74px">${kt(it.kind)}</span><span class="grow nw${sel?' b':''}">${esc(it.title)}</span><span class="c dim" style="width:230px">${esc(it.needs)}</span><span class="age" style="width:40px;text-align:right">${it.age}</span></div>`
  :`<div class="r1 row${sel?' sel':''}">${c(24,it.pos,'mono faint xs')}<span class="c row" style="width:74px">${kt(it.kind)}</span>${c(250,esc(it.title),'b')}${c(64,it.repo,'dim')}${c(260,esc(it.needs),'dim')}${c(64,it.profile,'faint xs')}${c(36,it.age,'faint xs')}<span class="c faint xs">${why(it)}</span></div>`;
 const QN=compact?Math.floor((h-32-36-24-24-24-36)/24):24,qsel=compact?items[0]:items[3];
 const headTxt=compact?`${n('total',S.total)} waiting · oldest ${S.oldest}`:`${n('total',S.total)} waiting · ${n('ask',S.k.ask)} asks · ${n('stuck',S.k.stuck)} stuck · ${n('pr',S.k.pr)} PRs · ${n('run',S.k.run)} runs · ${n('config',S.k.config)} config · oldest ${S.oldest}`;
 const colhead=compact?`${c(24,'#')}${c(74,'kind')}<span class="grow">title</span>${c(230,'what it needs')}<span class="c" style="width:40px;text-align:right">wait</span>`
  :`${c(24,'#')}${c(74,'kind')}${c(250,'title')}${c(64,'repo')}${c(260,'what it needs')}${c(64,'profile')}${c(36,'wait')}<span class="c">why here</span>`;
 const list=`<div class="sh row cap" style="gap:8px;padding-left:10px">${colhead}</div>${items.slice(0,QN).map(i=>qrow(i,i===qsel)).join('')}
 <div class="sh row faint xs">rows 1–${QN} of ${n('total',S.total)} · ${kbd('PgDn')} next page${compact?` · Handled: last 20 · ${kbd('End')}`:' · a click on a row selects it'}</div>`;
 const bucket=compact?'':`<div class="grow"></div><div class="bk row"><span class="cap">Handled</span><span class="faint xs">last 20 · not in the count · kept over a restart</span><span class="grow"></span><span class="faint xs row hk">${kbd('Enter')} opens one · ${kbd('Ctrl+Z')} steps back, newest first</span></div>
 ${handled.map(([what,k,t,r,when,back])=>`<div class="r1 row">${c(98,what,'ok xs b')}<span class="c row" style="width:74px">${kt(k)}</span>${c(250,esc(t))}${c(64,r,'dim')}${c(70,when,'faint xs')}<span class="c faint xs">${back}</span></div>`).join('')}
 <div class="sh row faint xs">15 more handled</div>`;
 const peek=compact?'':`<div class="peek" style="flex:none;width:400px">${(()=>{const d=IT[4];return `<div class="row" style="gap:8px">${kt('ask')}<span class="ttl nw">${d.it.title}</span></div><div class="dim sm">${d.meta} · asked ${d.it.age} ago · position ${d.it.pos}</div>
 <span class="cap">Question</span><div class="qn">${d.it.needs}</div>${d.opts.map((t,i)=>`<div class="sm row" style="gap:8px"><span class="mono faint">${i+1}</span><span>${t}</span></div>`).join('')}
 <div class="faint xs row hk">Read only. ${kbd('Enter')} puts it on the stage. Answers leave from there</div>${tailBox(d,d.tail.slice(-9))}${factsBlk(d,3)}`})()}</div>`;
 const keys=compact?[['Enter','put on stage'],['Space','mark'],['Shift+Down','snooze'],['.','all actions (+3)'],[',','menu'],['Esc','back']]
  :[['Enter','put on stage'],['Space','mark'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['s','sort'],['/','filter'],['.','all actions'],[',','menu'],['Esc','back']];
 return line(S,'Queue',cls,{onstage:0})+`<div class="stage"><div class="lhead row" style="${compact?'padding:0 10px;gap:10px':''}"><span class="t">Queue</span><span class="dim sm nw">${headTxt}</span><div class="flt row" style="${compact?'width:120px':''}">/ filter</div><span class="grow"></span>${compact?'':`<span class="faint xs row hk">by rank (wait × weight) · ${kbd('s')} by age, by kind</span>`}</div>
<div class="lbody"><div class="col grow" style="${compact?'':'border-right:1px solid var(--bd)'}">${list}${bucket}</div>${peek}</div>
${acts(keys,'',compact?'padding:0 10px;gap:10px':'')}</div>`}
page('11-lens-queue',1440,900,queueLens(1440,900,'mid'));

// ---------- 12: Sessions lens. Lines per column = floor((H - 32 - 36 - 36) / 24). Columns = floor((W - 360) / 330), at least 1.
// A line is a session row, a repository head or a fold line. The head text counts them apart.
const sname=X.name;const STALE={api:8,web:21,infra:13};const staleNames=Array.from({length:8},sname);
const ages=['now','4s','12s','31s','1m','2m','3m','5m','8m','11m','14m','17m','22m','25m','31m','40m','52m','1h','1h','2h','2h','3h','4h','5h'];
const peekS=()=>`<div class="peek"><div class="row" style="gap:8px">${m('mov')}<span class="ttl nw">Split the router module</span></div><div class="dim sm">acme/api · local · split-router-module · now</div>
 <div class="blk row" style="gap:8px"><span class="ok b fn">Working</span><span class="nw">running cargo test (44 tests)</span></div>
 <div class="tailbox"><div class="tailhead row"><span class="cap">Terminal tail</span><span class="grow"></span><span class="faint xs">live</span></div><div class="tailbody term">${tl(sh.slice(-18))}</div></div>
 <div class="blk col" style="gap:0;padding:8px 14px 2px"><span class="cap" style="height:22px">Facts</span>${[['Context','41%'],['Tokens','182k in / 24k out'],['PR','#489 · draft · checks 3 of 5']].map(([k,v])=>`<div class="kv row"><span class="k">${k}</span><span>${v}</span></div>`).join('')}</div></div>`;
function sessionsLens(w,h,cls,o={}){
 const compact=cls=='compact',per=Math.floor((h-104)/24),cols=compact?1:Math.max(1,Math.floor((w-360)/330)),L=per*cols;
 const avail=L-18,R=avail>=60?5:avail>=24?2:1,mt=Math.max(3,avail-3*R),Ms=[Math.ceil(mt/3),Math.round(mt/3),0];Ms[2]=mt-Ms[0]-Ms[1];if(o.stale)Ms[0]-=8;
 const fold=t=>`<div class="r1 row faint xs" style="padding-left:14px">▸ ${t}</div>`;
 const flat=[];
 Object.entries(repos).forEach(([r,v],ri)=>{const st=[['ask',v.need],['stuck',v.stuck],['mov',v.mov],['rev',v.rev],['quiet',v.quiet]];
  flat.push(`<div class="sh row" style="border-top:1px solid var(--bd)"><span class="b fn">▾ acme/${r}</span><span class="grow"></span>${st.map(([k,x])=>`<span class="row fn faint xs" style="gap:4px">${m(k)}${x}</span>`).join('')}</div>`);
  flat.push(fold(`${m('ask')} ${v.need} asks · ${m('stuck')} ${v.stuck} stuck — in the queue`));
  for(let i=0;i<Ms[ri];i++)flat.push([m('mov'),ages[i%24]]);flat.push(fold(`${v.mov-Ms[ri]} more moving`));
  for(let i=0;i<R;i++)flat.push([m('rev'),['1d','1d','2d','2d','3d'][i]]);flat.push(fold(`${v.rev-R} more ready for review`));
  if(o.stale&&r=='api'){flat.push(`<div class="r1 row sel sm" style="padding-left:14px"><span class="cb on"></span><span class="b">▾ 8 stale</span><span class="faint xs">quiet 14d or more · all 8 marked</span></div>`);
   staleNames.forEach((t,i)=>flat.push(`<div class="r1 row" style="padding-left:28px"><span class="cb on"></span>${m('quiet')}<span class="grow nw">${t}</span><span class="age">${[41,38,33,29,26,22,19,16][i]}d</span></div>`))}
  else flat.push(fold(`<span class="cb"></span> ${STALE[r]} stale · quiet 14d or more`));
  flat.push(fold(`${v.quiet-STALE[r]} more quiet · newest 14m`))});
 let first=!o.stale;const srow=x=>{if(typeof x=='string')return x;const sel=first;first=false;const t=sel?'Split the router module':sname();
  return `<div class="r1 row${sel?' sel':''}" style="padding-left:14px">${x[0]}<span class="${compact?'fn':'grow'} nw${sel?' b':''}" style="${compact?'width:230px':''}">${t}</span>${compact?`<span class="grow nw mono xs faint">${sel?'Bash(cargo test -p api router)  44 passed':'Edit(src/…)'}</span>`:''}<span class="age">${x[1]}</span></div>`};
 const vis=flat.slice(0,L),rows=vis.filter(x=>typeof x!='string'||x.includes('padding-left:28px')).length,pages=Math.ceil(flat.length/L);
 const colsH=Array.from({length:cols},(_,i)=>`<div class="lcol" style="${compact?'width:auto;flex:1;border-right:none':''}">${vis.slice(i*per,(i+1)*per).map(srow).join('')}</div>`).join('');
 const headTxt=compact?`${n('sessions',2000)} · ${n('ask',F.k.ask)} asks · ${n('stuck',F.k.stuck)} stuck`:`${n('sessions',2000)} sessions · ${n('ask',F.k.ask)} asks · ${n('stuck',F.k.stuck)} stuck · ${n('mov',F.f.mov)} moving · ${n('rev',F.f.rev)} review · ${n('quiet',F.f.quiet)} quiet`;
 const right=`${vis.length} lines: ${rows} sessions, ${vis.length-rows} heads and folds · page 1 of ${pages}${compact?'':` · by repo · `}`;
 const keys=o.stale?[['Space','mark'],[['Shift+Down','Shift+Up'],'extend'],['a','archive…'],['.',`snooze, pin, mute ${n('marked',8)}…`],['Esc','clear marks'],[',','menu']]
  :compact?[['Enter','open'],['t','terminal view'],['Space','mark'],['a','archive…'],['.','all actions (+3)'],[',','menu'],['Esc','back']]
  :[['Enter','open'],['t','terminal view'],['Space','mark (on a fold: all in it)'],['a','archive…'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['h l','fold'],['/','filter'],['.','all actions'],[',','menu'],['Esc','back']];
 return {lines:vis.length,rows,html:line(F,'Sessions',cls,{onstage:0})+`<div class="stage"><div class="lhead row" style="${compact?'padding:0 10px;gap:10px':''}"><span class="t">Sessions</span><span class="dim sm nw">${headTxt}</span><div class="flt row" style="${compact?'width:110px':''}">/ filter</div><span class="grow"></span><span class="faint xs row hk">${right}${compact?'':kbd('v')+' layout'}</span></div>
<div class="lbody">${colsH}${compact?'':peekS()}</div>
${acts(keys,'',compact?'padding:0 10px;gap:10px':'')}${o.over||''}</div>`}}
const SL=sessionsLens(1440,900,'mid');assert.equal(SL.lines,99);
page('12-lens-sessions',1440,900,SL.html);

// ---------- 13, 14: all clear, and a filter that hides the queue
const away=[['14:52','mov','Port the router tests opened PR #487','acme/api'],['14:31','mov','Workflow nightly-deps finished: 3 sessions started','workflow'],['14:18','rev','Add request tracing was merged by mira-k','acme/api #471'],['14:05','mov','Retry with jitter: checks running','acme/api #488'],['13:40','quiet','Schedule release-notes ran (ok)','schedule'],['13:22','quiet','Fix the import paths went quiet','acme/web']];
const clear=(S,o)=>line(S,o.filter?'Filtered':'Clear','mid',{...o,onstage:0})+`<div class="stage"><div class="body"><div class="main" style="padding:28px 28px 16px 32px;gap:16px">
 <div class="col" style="gap:6px"><div style="font-size:20px;font-weight:700">${o.filter?'Nothing in Work needs you.':'Nothing needs you.'}</div>
 ${o.filter?`<div class="dec warn row" style="gap:10px;padding:8px 12px">${m('ask')}<span class="b">${n('hidden',o.hidden)} items wait in Personal.</span><span class="dim">The profile filter hides them. Oldest 1d.</span><span class="grow"></span>${kl('Shift+P','profile…')}${kl('Ctrl+Shift+P','filter off')}</div>`:`<div class="dim" style="font-size:14px">${S.f.mov} sessions are moving. All sources checked 40s ago.</div>`}</div>
 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">While you were away</span><span class="grow"></span><span class="faint xs row hk">1h 12m · ${kbd('Alt+F')} feed</span></div><div class="tbl">${away.map(([t,k,s,src])=>`<div class="mrow row"><span class="mono xs faint fn" style="width:44px">${t}</span>${m(k)}<span class="grow nw">${s}</span><span class="faint xs fn">${src}</span></div>`).join('')}</div></div>
 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">Moving now</span><span class="grow"></span><span class="faint xs">5 of ${o.filter?150:S.f.mov}</span></div><div class="tbl">${[['Split the router module','acme/api','Bash(cargo test -p api router)  44 passed','12s'],['Retry with jitter','acme/api','Bash(gh pr checks 488 --watch)','4s'],['Port the router tests','acme/api','Read(tests/router/fixtures.rs)','18s'],['Cache rate limiter','acme/web','Edit(src/limits/cache.ts)  +38 -12','21s'],['Tidy email templates','acme/infra','Write(templates/reset.mjml)  +64','40s']].map(([t,r,l,a])=>`<div class="mrow row">${m('mov')}<span class="b nw fn" style="width:190px">${t}</span><span class="faint xs nw fn" style="width:80px">${r}</span><span class="mono xs dim grow nw">${esc(l)}</span><span class="faint xs fn">${a}</span></div>`).join('')}</div></div>

 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">Ready for review</span><span class="grow"></span><span class="faint xs">6 of ${o.filter?220:S.f.rev} · not in the queue until a PR is open</span></div><div class="tbl">${[['Migrate release notes','acme/api','finished · 14 files changed · no PR yet','1d'],['Tidy rate limiter','acme/web','finished · tests pass · no PR yet','1d'],['Port image resizer','acme/infra','finished · 3 files changed','1d'],['Document feature flags','acme/api','finished · docs only','2d'],['Speed up email templates','acme/web','finished · benchmark attached','2d'],['Harden login form','acme/api','finished · 6 files changed','3d']].map(([t,r,l,a])=>`<div class="mrow row">${m('rev')}<span class="b nw fn" style="width:190px">${t}</span><span class="faint xs nw fn" style="width:80px">${r}</span><span class="dim grow nw sm">${l}</span><span class="faint xs fn">${a}</span></div>`).join('')}</div></div>
</div><div class="side" style="padding-top:28px"><span class="cap">Start</span>
 ${[['Ctrl+K','','New session…'],['Alt+S','','Sessions'],['Alt+R','','Pull requests'],['Alt+O','','Workflows'],['Alt+G','','Queue: what you handled']].map(([a,b,l])=>`<div class="big row">${kbd(a)}${b?kbd(b):''}<span class="grow">${l}</span></div>`).join('')}
 <div class="blk col" style="gap:10px;margin-top:6px"><span class="cap">Usage</span>${[['5h',62],['7d',31]].map(([l,p])=>`<div class="col" style="gap:6px"><div class="row sm"><span>${l}</span><span class="grow"></span><b>${p}%</b></div><div class="bar"><div style="width:${p}%"></div></div></div>`).join('')}<div class="faint xs">resets 22:52</div></div></div></div>
${acts([['Ctrl+K','new session…'],...END])}</div>`;
page('13-all-clear',1440,900,clear(Z,{}));
// The Line shows the filtered set (Work): 0 waiting, its kinds as dim zeros, and how many the filter hides.
const W=X.check({total:0,oldest:null,k:{ask:0,stuck:0,pr:0,run:0,config:0},f:{mov:150,rev:220,quiet:1016},prof:[['Work',0]],next:[]},1386);
page('14-filter-hides-queue',1440,900,clear(W,{filter:true,hidden:14}));

// ---------- 16: three panes at 1920
const qpane=`<div class="pane"><div class="pnh row"><span class="pn fn">3</span><span class="b nw">Queue</span><span class="faint xs nw">${F.total} waiting · oldest ${F.oldest}</span></div>
 <div class="col" style="flex:1;min-height:0">${items.slice(0,36).map((it,i)=>`<div class="r1 row${i?'':' sel'}"><span class="c mono faint xs" style="width:22px">${it.pos}</span><span class="c row" style="width:70px">${kt(it.kind)}</span><span class="grow nw${i?'':' b'}">${esc(it.title)}</span><span class="c dim" style="width:260px">${esc(it.needs)}</span><span class="age">${it.age}</span></div>`).join('')}<div class="sh row faint xs">rows 1–36 of ${F.total} · ${kbd('PgDn')}</div></div>
 <div class="acts row" style="padding:0 10px;gap:12px">${[['Enter','put on stage'],['Shift+Down','snooze'],['/','filter'],['.','all actions'],[',','menu']].map(a=>kl(...a)).join('')}</div></div>`;
page('16-focus-three-panes-1920',1920,1080,line(F,'Terminal','wide',{onstage:0,next:items.slice(0,3)})+`<div class="panes">${termPane(1,STRIP.idle,{short:true})}${prPane(2,{short:true})}${qpane}</div>`);


// =====================================================================================
// Round 5: new screens
// =====================================================================================
const dlg=(title,body,key,keylabel,note,st)=>`<div class="scrim"></div><div class="dlg" style="${st}"><div class="t">${title}</div>${body}<div class="row" style="gap:14px">${kl(key,keylabel)}${kl('Esc','cancel')}</div><div class="faint xs wrap">${note}</div></div>`;

// ---------- 21: a stuck item on the stage (T3)
const stk=items.find(i=>i.kind=='stuck');
const stail=[['f','~/acme/web  claude/cache-rate-limiter  local  profile Work'],['u','> Cache the rate limiter lookups for 30 s'],['f',''],['f','● Read(src/limits/cache.ts)  142 lines'],['f','● Edit(src/limits/cache.ts)  +38 -12'],['f','● Bash(pnpm test -- limits)  57 passed'],['f','● Bash(git push)  ok'],['f','● Bash(gh pr checks 93 --watch)  test (ubuntu) failed'],['u','Two tests fail only on CI: they read the clock twice and the cache'],['u','returns the first value. I will make the clock injectable.'],['f',''],['f','● Edit(src/limits/clock.ts)  +21 -3'],['f','● Bash(git push)  ok'],['f','● Bash(gh pr checks 93 --watch)  test (ubuntu) failed'],['f','● Edit(tests/limits/window.test.ts)  +9 -9'],['f','● Bash(git push)  ok'],['f','● Bash(gh pr checks 93 --watch)  test (ubuntu) failed'],['u','The same two tests fail a third time. The CI image pins Node 18 and'],['u','the fake timers behave differently there. I stop here: the next step'],['u','is either to pin the test to Node 20 or to change the CI image.'],['f',''],['f','✗ test (ubuntu)  2 of 318 failed   limits/window.test.ts:41, :88']];
const dS={it:stk,meta:'acme/web · local · Work · PR #93',branch:'claude/cache-rate-limiter',nfiles:4,changed:[['src/limits/cache.ts',38,12],['src/limits/clock.ts',21,3],['tests/limits/window.test.ts',9,9]],
 recap:['Added a 30 s cache in front of the rate limiter lookups. Local tests pass.','On CI two timer tests fail. It tried three fixes, then stopped.'],
 facts:[['Checks','4 of 5 passed · 1 failed'],['Context','37%'],['Tokens','74k in / 9k out'],['Branch','5 commits ahead of main'],['Diff','<span class="add">+68</span> <span class="del">−24</span> · 4 files'],['PR','#93 · open']]};
page('21-triage-stuck',1440,900,line(F,'Triage','mid',{onstage:1,next:items.slice(stk.pos,stk.pos+1)})+`<div class="stage"><div class="phead warnh row"><span class="kword row fn">STUCK</span><span class="pos fn">${P(F,stk.pos)}</span>${m('stuck')}<span class="ttl fn">${esc(stk.title)}</span><span class="dim sm nw">${dS.meta}</span><span class="grow"></span><span class="faint xs fn">here because: stuck, waited ${stk.age} (stuck weighs 2×) · no question, so answer keys are off</span></div>
<div class="body"><div class="main">${topRow(dS)}${tailBox(dS,stail)}</div><div class="side">${factsBlk(dS)}${nextBlk(F,dS)}<div class="grow"></div>
 <div class="dec warn col"><div class="row" style="gap:8px">${m('stuck')}<span class="cap yel">Stuck · CI failed</span><span class="grow"></span><span class="xs faint">stopped ${stk.age} ago</span></div>
 <div class="qn">test (ubuntu) failed 3 times in a row</div><div class="sm dim wrap">2 of 318 tests: limits/window.test.ts:41 and :88. It asks nothing. It waits for a direction.</div>
 <div class="will row"><span class="wrap">Nothing can be sent with one key here. Give it a direction, or look in its terminal.</span></div>
 <div class="row" style="gap:14px">${kl('f','follow up…')}${kl('t','terminal view')}</div></div></div></div>
${acts([['f','follow up…'],['t','terminal view'],['Alt+Enter','type in it'],['Shift+O','PR beside'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],['a','archive…'],['Shift+X','terminate…'],...END])}</div>`);

// ---------- 22, 23: the short pane after a send (it stays), and under 560 px
Object.defineProperty(STRIP,'sentopen',{get:()=>`<div class="strip oks row"><span class="b fn">sent</span><span class="nw"><b>y</b> to ${arrival.title} · delivered · shown below</span><span class="grow"></span>${kbd('Esc')}<span class="fn">back to the terminal</span></div>`});
page('22-short-pane-sent',1440,900,line(F,'Answer','mid',{next:items.slice(0,1),onstage:0})+`<div class="panes">${termPane(1,STRIP.sentopen,{over:inset('sent')})}${prPane(2)}</div>`);
const qpaneN=rows=>`<div class="pane"><div class="pnh row"><span class="pn fn">3</span><span class="b nw">Queue</span><span class="faint xs nw">${n('total',A.total)} waiting · oldest ${A.oldest}</span></div>
 <div class="col" style="flex:1;min-height:0">${items.slice(0,rows).map((it,i)=>`<div class="r1 row${i?'':' sel'}"><span class="c mono faint xs" style="width:22px">${it.pos}</span><span class="c row" style="width:70px">${kt(it.kind)}</span><span class="grow nw${i?'':' b'}">${esc(it.title)}</span><span class="c dim" style="width:170px">${esc(it.needs)}</span><span class="age">${it.age}</span></div>`).join('')}<div class="sh row faint xs">rows 1–${rows} of ${n('total',A.total)} · ${kbd('PgDn')}</div></div>
 <div class="acts row" style="padding:0 10px;gap:12px">${[['Enter','put on stage'],['Shift+Down','snooze'],['.','all actions (+2)'],[',','menu']].map(a=>kl(...a)).join('')}</div></div>`;
page('23-short-pane-narrow-1600',1600,900,line(A,'Answer','wide',{onstage:1,next:items.slice(0,1)})+`<div class="panes">${termPane(1,`<div class="strip ask row">${kt('ask')}<span class="b nw">${arrival.title}</span><span class="nw">· 12s</span><span class="grow"></span>${kbd('Esc')}<span class="fn">terminal</span></div>`,{over:inset(undefined,{narrow:true}),short:true})}${prPane(2,{short:true})}${qpaneN(30)}</div>`);

// ---------- 24: the stray-key lock. A key that means nothing on this item turns the answer keys off.
page('24-stray-key-lock',1440,900,triage(F,IT[1],P(F,1),'mid',{lock:'r'}));

// ---------- 25: a confirm takes the key that asked, again. Here: approve.
const confirmApprove=()=>dlg('Approve #471 Add request tracing?',`<div class="sm wrap">By mira-k, in acme/api. Commit <span class="mono">77b0d13</span>. Checks 5 of 5 passed. You opened 2 of 23 files.</div><div class="sm dim wrap">Neil sends one approving review for this commit. If the head moves first, nothing is approved.</div>`,'Ctrl+Enter','approve','Any other key closes this.','left:460px;top:300px');
// (page is added after prPage is defined, below)

// ---------- 26, 27, 28, 29: lenses at 1920, 760 and zoom 200 %; a marked stale fold with its confirm
const SL19=sessionsLens(1920,1080,'wide');page('26-lens-sessions-1920',1920,1080,SL19.html);
const SL76=sessionsLens(760,800,'compact');page('27-lens-sessions-760',760,800,SL76.html);
page('28-lens-queue-zoom200',720,450,queueLens(720,450,'compact'),{zoom:2});
const confirmArchive=()=>dlg('Archive 8 sessions?',`<div class="sm dim">acme/api · all quiet for 14 days or more · none has an open pull request · none is in the queue</div><div class="col" style="gap:0">${staleNames.map((t,i)=>`<div class="tr row${i?'':' first'}">${m('quiet')}<span class="grow nw">${t}</span><span class="faint xs">${[41,38,33,29,26,22,19,16][i]}d</span></div>`).join('')}</div>`,'Ctrl+Enter','archive 8','Any other key closes this. Ctrl+Z takes the archive back.','left:460px;top:230px');
const SLst=sessionsLens(1440,900,'mid',{stale:true,over:confirmArchive()});page('29-lens-stale-confirm',1440,900,SLst.html);

// ---------- 30: all sources down. Never "Nothing needs you."
page('30-sources-down',1440,900,line(F,'Stale','mid',{onstage:0,chip:'stale: all sources 6m'})+`<div class="stage"><div class="body"><div class="main" style="padding:28px 28px 16px 32px;gap:16px">
 <div class="col" style="gap:8px"><div style="font-size:20px;font-weight:700">Cannot check anything.</div>
 <div class="dec warn col" style="gap:6px;padding:10px 14px"><div class="row" style="gap:8px">${m('stuck')}<span class="b">Shown: the last known state, 6 minutes old.</span></div><div class="sm wrap">GitHub: no route to api.github.com (3 tries). Local sessions: the backend does not answer. Cloud sessions: not signed in.</div>
 <div class="sm dim wrap">Answers are off until one check passes, because a question can have changed. Terminals of local sessions still work.</div><div class="row" style="gap:14px">${kl('r','check now')}${kl('Alt+G','queue, as last known')}${kl('Ctrl+,','settings')}</div></div></div>
 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">Waiting, as last known at 14:02</span><span class="grow"></span><span class="faint xs">6 of ${n('total',F.total)}</span></div><div class="tbl">${items.slice(0,6).map(i=>`<div class="mrow row"><span class="row fn" style="width:74px">${kt(i.kind)}</span><span class="b nw fn" style="width:230px">${esc(i.title)}</span><span class="faint xs nw fn" style="width:80px">acme/${i.repo}</span><span class="dim grow nw sm">${esc(i.needs)}</span><span class="faint xs fn">${i.age}</span></div>`).join('')}</div></div>
 <div class="blk col" style="padding:10px 16px 4px;gap:0"><div class="row" style="height:24px"><span class="cap">Sources</span><span class="grow"></span><span class="faint xs">tries every 30 s</span></div><div class="tbl">${[['GitHub','no route to api.github.com','last ok 14:02'],['Local backend','no answer on the socket','last ok 14:02'],['claude.ai','not signed in','last ok 13:58'],['Slack','token ok, network down','last ok 14:01']].map(([a,b,c2])=>`<div class="mrow row"><span class="yel xs fn" style="width:44px">down</span><span class="b nw fn" style="width:190px">${a}</span><span class="dim grow nw sm">${b}</span><span class="faint xs fn">${c2}</span></div>`).join('')}</div></div>
</div><div class="side" style="padding-top:28px"><span class="cap">Still works</span>
 ${[['Ctrl+K','New session… (starts when the backend is back)'],['Alt+S','Sessions, as last known'],['t','Terminal of the session in focus']].map(([a,l])=>`<div class="big row" style="height:auto;min-height:40px;padding:8px 12px">${kbd(a)}<span class="grow wrap sm">${l}</span></div>`).join('')}</div></div>
${acts([['r','check now'],['Alt+G','queue'],...END],'answer keys are off: the state is 6m old')}</div>`);

// ---------- 31: eight options, a long option and a long question. Nothing pages; the card grows; text is cut at a word.
const dL={it:{...items[3],title:'Dark mode',needs:'The chart colours fail contrast on the dark background in 31 files. Which palette should the charts use, and should the legends, the sparkline fills and the export-to-PNG renderer follow the same choice or keep the light palette for printed reports?'},why:'here because: ask, waited 19h (asks weigh 4×)',meta:IT[4].meta,tail:[...tail4.slice(0,26),['q','? The chart colours fail contrast on the dark background in 31'],['q','  files. Which palette should the charts use, and should the'],['q','  legends, the sparkline fills and the export-to-PNG renderer'],['q','  follow the same choice or keep the light palette for printed'],['q','  reports?'],['q','  1) Reuse the app dark tokens   2) Dedicated palette, 8 hues'],['q','  3) Keep light, dark outline    4) Dedicated, legends follow …  (8)']],branch:IT[4].branch,recap:IT[4].recap,facts:IT[4].facts,
 opts:['Reuse the app dark tokens, desaturated 15%','Dedicated chart palette, 8 hues','Keep the light palette, add a dark outline','Dedicated palette; legends follow, exports keep light','Dedicated palette; legends and sparklines follow','Dedicated palette everywhere, and regenerate the 212 stored PNG exports in a background job after the release','App tokens for charts, light palette for exports','Ask the design channel first']};
page('31-many-options-long-question',1440,900,triage(F,dL,P(F,4),'mid',{sel:5,next:items.slice(4,7),optcut:44,nochanged:true,nfacts:3}));

// ---------- 33, 34: answered elsewhere; not sent
const elsewhere=`<div class="dec col" style="background:var(--raised);border-color:var(--ctl)"><div class="row" style="gap:8px"><span class="cap">Answered elsewhere</span><span class="grow"></span><span class="xs faint">12s ago</span></div>
 <div class="qn">Drop the legacy token table?</div><div class="sm wrap">Someone answered <b>n</b> in the session's own terminal. Nothing was sent from here. Your selection was cleared.</div>
 <div class="will row"><span class="wrap">This item left the queue. Nothing moves until you press a key.</span></div><div class="row" style="gap:14px">${kl('Down','next item')}${kl('t','terminal view')}</div></div>`;
page('33-answered-elsewhere',1440,900,line(B,'Triage','mid',{onstage:0,next:items.slice(1,4)})+`<div class="stage"><div class="phead row"><span class="pos fn">was 1 of 75</span>${m('mov')}<span class="ttl fn">Rotate auth tokens</span><span class="dim sm nw">${IT[1].meta}</span><span class="grow"></span><span class="faint xs fn">not in the queue any more · ${n('total',B.total)} wait</span></div>
<div class="body"><div class="main">${topRow(IT[1])}${tailBox(IT[1],[...tail1.slice(4,30),['q','? Drop the legacy token table?  (y/n)  n'],['u','Understood. The legacy table stays. I will mark the cleanup step as skipped.']])}</div><div class="side">${factsBlk(IT[1])}<div class="grow"></div>${elsewhere}</div></div>
${acts([['Down','next'],['t','terminal view'],['Alt+Enter','type in it'],['i','reply'],['Shift+O','PR beside'],['f','follow up…'],...END],'answer keys are off: nothing waits here')}</div>`);
page('34-not-sent',1440,900,triage(F,IT[1],P(F,1),'mid',{fail:'the question on the screen changed while you answered.'}));

// ---------- 35: the only item was skipped
const ONE=X.check({total:1,oldest:'2d',k:{ask:1,stuck:0,pr:0,run:0,config:0},f:{mov:231,rev:330,quiet:1438},prof:[['Work',1],['Personal',0]],next:[]});
page('35-only-item-skipped',1440,900,triage(ONE,{...IT[1],why:'skipped once · nothing else waits, so it is here again'},P(ONE,1),'mid',{skipnote:true,keep:7}));

// ---------- 36: the terminal is dead
page('36-terminal-dead',1440,900,line(F,'Focus','mid',{onstage:0,next:items.slice(0,1)})+`<div class="panes"><div class="pane foc"><div class="pnh row"><span class="pn fn">1</span>${m('quiet')}<span class="b nw">Split the router module</span><span class="faint xs nw">terminal · local · ended</span></div>
 <div class="tabs row"><span class="tab row">agent</span><span class="tab on row">zsh 1 (ended)</span><span class="tab row">history</span></div>
 <div class="strip stk row"><span class="b fn">terminal ended</span><span class="nw">zsh 1 · exit 1 · 3m ago · keys are not sent anywhere</span><span class="grow"></span>${kbd('Alt+T')}<span class="fn">start a new one</span></div>
 <div class="term col" style="flex:1;min-height:0;padding:8px 12px;justify-content:flex-end;color:var(--faint)">${tl(sh.slice(0,17).map(([a,b])=>['f',b]))}<div class="tl">[process exited: 1]</div></div>
 <div style="padding:12px"><div class="dec warn col"><div class="row" style="gap:8px"><span class="cap yel">This terminal ended</span><span class="grow"></span><span class="xs faint">3m ago</span></div>
 <div class="qn">The shell exited with status 1.</div><div class="sm wrap">What you see is its last screen. It takes no keys. The session and its agent tab are not affected.</div>
 <div class="row" style="gap:14px">${kl('Alt+T','start a new shell here')}${kl('Alt+1','agent tab')}${kl('Esc','back')}</div></div></div>
 <div class="acts row" style="padding:0 10px;gap:12px">${[['Alt+T','new shell'],['Alt+1','agent'],['f','follow up…'],['.','all actions'],[',','menu'],['Esc','back']].map(a=>kl(...a)).join('')}<span class="grow"></span><span class="faint xs nw">no key reaches a PTY</span></div></div>${prPane(2)}</div>`);

// ---------- 37: two Neil-itself items
const N2=X.check({...F,total:77,k:{...F.k,neil:2},prof:[['Work',F.prof[0][1]+2],F.prof[1]]});
page('37-two-neil-items',1440,900,line(N2,'Triage','mid',{onstage:1,next:[{kind:'Neil',title:'Update 0.19.2 is ready',repo:'restart',age:'2h'}]})+`<div class="stage"><div class="phead kind row"><span class="kword row fn">NEIL</span><span class="pos fn">${P(N2,1)}</span><span class="ttl fn">Slack needs a new token</span><span class="dim sm nw">integration · since 09:12</span><span class="grow"></span><span class="faint xs fn">here because: Neil items come first · 1 of ${n('neil',2)} · answer keys are off</span></div>
<div class="body"><div class="main">
 <div class="blk col"><span class="cap">What happened</span><div class="prose">Slack rejected the token at 09:12 (invalid_auth). Neil stopped reading Slack. Nothing was lost on the Slack side.</div><div class="prose dim">Until it is fixed: no Slack threads in the feed, no mentions in the queue, and sessions cannot post their summaries.</div></div>
 <div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Affected</span></div>${[['Feed','Slack items stop at 09:12 · 5h old'],['Queue','mentions are not counted'],['Sessions','3 summaries wait to be posted']].map(([a,b])=>`<div class="kv row"><span class="k">${a}</span><span class="nw">${b}</span></div>`).join('')}</div>
 <div class="blk col"><span class="cap">The other Neil item</span><div class="row" style="gap:8px">${kt('Neil')}<span class="b">Update 0.19.2 is ready</span><span class="faint xs">2h</span></div><div class="sm dim">Restart to install. ${kbd('Down')} goes to it.</div></div>
 <div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">Last-known fleet</span><span class="grow"></span><span class="faint xs">as of 14:02 · ${n('sessions',2000)} sessions</span></div>${[['mov','moving',N2.f.mov],['rev','review',N2.f.rev],['quiet','quiet',N2.f.quiet]].map(([k,w,v])=>`<div class="kv row"><span class="row fn" style="gap:8px;width:120px">${m(k)}${w}</span><span class="mono">${n(k,v)}</span></div>`).join('')}</div><div class="grow"></div></div>
<div class="side"> <div class="blk col" style="gap:0;padding:8px 14px 2px"><div class="row" style="height:22px"><span class="cap">${n('others',N2.total-N2.k.neil)} others wait</span><span class="grow"></span><span class="faint xs">after the Neil items</span></div>${items.slice(0,5).map(i=>`<div class="kv row"><span class="row fn" style="width:60px">${kt(i.kind)}</span><span class="grow nw">${esc(i.title)}</span><span class="faint xs fn">${i.repo} · ${i.age}</span></div>`).join('')}</div><div class="grow"></div><div class="dec col" style="background:var(--raised);border-color:var(--ctl)"><div class="row" style="gap:8px"><span class="cap">Neil needs a fix</span><span class="grow"></span><span class="xs faint">since 09:12</span></div>
 <div class="qn">Give Slack a new token.</div><div class="sm wrap dim">Opens Settings › Integrations › Slack. Nothing is changed until you save there.</div><div class="row" style="gap:14px">${kl('o','open the fix')}${kl('Shift+Down','snooze')}</div></div></div></div>
${acts([['o','open the fix'],['Down','next'],['Shift+Down','snooze'],['Shift+Up','pin'],['Shift+Right','mute'],...END],`${n('others',N2.total-N2.k.neil)} others wait`)}</div>`);

// ---------- 38: the cancel window (opt-in, ui.send_delay = 2)
page('38-cancel-window',1440,900,triage(F,IT[4],P(F,4),'mid',{sel:1,next:items.slice(4,7),delay:'14:02:09'}));

// ---------- 39: first start after the classic layout
const moved=[['Shift+I','inbox','the stage: it is the inbox now'],['Ctrl+1 … Ctrl+6','views','Alt+G  S  R  O  F  L  D · Ctrl+, settings'],['Tab','next view','next pane · views: Alt keys'],['/','filter the rail','find inside the pane · , finds anything'],['Shift+U  Shift+N','updates, notices',', and type the name'],['Enter (run, PR)','rerun, open','Shift+R rerun… · o open'],['y in a confirm','confirm','Ctrl+Enter'],['Ctrl+Shift+T','leave terminal','the same']];
const firstRun=()=>`<div class="scrim"></div><div class="dlg" style="left:360px;top:150px;width:720px"><div class="t">This is the Stage layout</div><div class="sm dim wrap">The oldest thing that waits for you is on the stage. The bar on top counts the rest. Keys that changed:</div>
 <div class="col" style="gap:0"><div class="tr row first cap"><span class="fn" style="width:150px">old key</span><span class="fn" style="width:130px">it was</span><span>now</span></div>${moved.map(([a,b,c2])=>`<div class="tr row"><span class="mono xs fn" style="width:150px">${a}</span><span class="dim fn" style="width:130px">${b}</span><span class="nw">${c2}</span></div>`).join('')}</div>
 <div class="sm wrap">Typed text never answers: ${kbd('y')} ${kbd('n')} ${kbd('1')}–${kbd('9')} select only as the first key after a key that types nothing. A stray letter locks the pane; ${kbd('Esc')} unlocks.</div>
 <div class="row sm dim" style="gap:12px;flex-wrap:wrap">Queue order keys:${kl('Down','next')}${kl('Shift+Down','snooze')}${kl('Shift+Up','pin')}${kl('Shift+Right','mute')}</div>
 <div class="row" style="gap:14px">${kl('Esc','close')}${kl('F1','all keys')}${kl('Ctrl+,','settings › layout: classic')}</div><div class="faint xs wrap">Shown once. An old key that moved shows a one-line note with the new key the first three times you press it.</div></div>`;
// ---------- 61: the new-session dialog (Ctrl+K) over the stage
const nsField=(lab,val,o={})=>`<div class="col" style="gap:4px;flex:${o.flex||1};min-width:0"><span class="cap">${lab}</span><div class="row" style="min-height:${o.h||30}px;padding:${o.h?'8px':'0'} 10px;border:${o.focus?'2px solid var(--acc)':'1px solid var(--ctl)'};border-radius:5px;background:var(--bg);font:13px var(--mono);${o.h?'align-items:flex-start;':''}${o.faint?'color:var(--faint)':''}"><div class="${o.h?'col':'row'}" style="gap:2px;width:100%">${val}</div></div></div>`;
const newSession=()=>`<div class="scrim"></div><div class="dlg" style="left:340px;top:120px;width:760px;gap:14px"><div class="row" style="gap:10px"><span class="t">New session</span><span class="grow"></span><span class="faint xs">draft kept if you close it</span></div>
 <div class="row" style="gap:12px">${nsField('Repository','<span>acme/api</span>',{flex:2})}${nsField('Branch / base','<span>main</span>',{flex:1})}${nsField('Profile','<span>Work</span>',{flex:1})}</div>
 <div class="col" style="gap:4px"><span class="cap">Where</span><div class="row" style="gap:10px"><div class="row b" style="height:30px;padding:0 16px;border:2px solid var(--acc);border-radius:5px;background:var(--sel)">local</div><div class="row dim" style="height:30px;padding:0 16px;border:1px solid var(--ctl);border-radius:5px;background:var(--raised)">cloud</div><span class="faint xs">local runs on this computer. cloud runs on claude.ai and is only watched here.</span></div></div>
 ${nsField('Prompt','<span>Drop the legacy token table once the dual-read has run for a week.</span><span>Add the migration with a down script, run the auth tests, and open a draft PR.</span><span style="color:var(--faint)">Keep the change to src/auth and migrations.</span><div class="row" style="gap:0"><div class="caret"></div></div>',{h:108,focus:true})}
 <div class="row" style="gap:14px;flex-wrap:wrap">${kl('Tab','next field')}${kl('Enter','new line')}${kl('Ctrl+Enter','start')}${kl('Esc','close (draft kept)')}</div></div>`;
page('61-new-session-dialog',1440,900,triage(F,IT[1],P(F,1),'mid',{over:newSession()}));
page('39-first-run-from-classic',1440,900,triage(F,IT[1],P(F,1),'mid',{over:firstRun()}));

// ---------- 32, 25: approve refused; the approve confirm
page('32-approve-refused',1440,900,prPage({card:`<div class="dec warn col"><div class="row" style="gap:8px">${m('stuck')}<span class="cap yel">Not approved</span><span class="grow"></span><span class="xs faint">4s ago</span></div>
 <div class="qn">GitHub refused: the head moved.</div><div class="sm wrap">It was 77b0d13 when you confirmed. It is 9c1e4aa now (1 new commit by mira-k). Nothing changed on GitHub.</div>
 <div class="will row"><span class="wrap">The approval was pinned to the commit you saw. Look at the new commit, then ask again.</span></div><div class="row" style="gap:14px">${kl('d','diff of 9c1e4aa')}${kl('o','open on GitHub')}</div></div>`}));
page('25-confirm-approve',1440,900,prPage({over:confirmApprove()}));

// ---------- key caps: every chip must be in the §8 list of round6.md; keys.md is the table of what is drawn.
const ALLOW=new Set([',','Ctrl+P','Ctrl+Shift+Space','Alt+G','Alt+S','Alt+R','Alt+O','Alt+F','Alt+L','Alt+D','Ctrl+,','Alt+V','Alt+C','Alt+B','Alt+Enter','Tab','Shift+Tab','Down','Up','PgUp','PgDn','End','/','.','?','F1','Esc','Ctrl+Enter','Enter','Ctrl+Z','Shift+O','Ctrl+K','Shift+P','Ctrl+Shift+P','Ctrl+T','Ctrl+=','Ctrl+-','Ctrl+0','Ctrl+Shift+T','Ctrl+Shift+L','Ctrl+Shift+N','Ctrl+Shift+C','Ctrl+Shift+V','y','n','i','t','f','a','Shift+X','Shift+Down','Shift+Up','Shift+Right','Shift+S','e','w','b','o','[',']','Alt+T','Alt+X','Alt+H','Alt+1','r','Shift+D','Shift+R','Shift+A','Shift+M','d','l','k','u','c','j','h','h l','v','s','Space','Shift+J','Shift+K','Shift+G','Ctrl+N','F2','Alt+J','Alt+K','Shift+F','Ctrl+Shift+A']);
const BAD=[/^[zmp]$/,/^g$/,/^x$/,/^Alt\+[QAIW,]$/,/PgDn full pane/,/again/i];
for(const c of CHIPS){assert(ALLOW.has(c.k)||/^\d(–\d)?$/.test(c.k)||/^1–\d+$/.test(c.k),`${c.page}: chip key cap "${c.k}" is not in round6.md §8`);
 assert(!BAD.some(r=>r.test(c.k)||r.test(c.l)),`${c.page}: forbidden chip "${c.k} ${c.l}"`)}
{const grp=nm=>{const k=+nm.slice(0,2);return [1,2,3,15,17,18,19,20,21,24,25,31,32,34,35,37,38,39,61].includes(k)?'Triage (stage)':[4,5,33].includes(k)?'Handled and recovery':[6,7,8,9,10,16,22,23,36].includes(k)?'Terminal, strip, short pane, menu':[11,12,26,27,28,29].includes(k)?'Lenses and their confirm':'Clear, filter, sources down'};
 const by={};for(const c of CHIPS){const g=grp(c.page),id=c.k+'\u0000'+c.l,o=((by[g]=by[g]||{})[id]=by[g][id]||{k:c.k,l:c.l,p:new Set()});o.p.add(c.page.slice(0,2))}
 let md='# Chips drawn on pages 01-39, 61 and 62 (generated by build.cjs; do not edit)\n\nEvery key cap is in round6.md section 8. The build fails on a cap that is not, and on `g`, `x`, `Alt+Q`, `Alt+A`, `Alt+I`, `Alt+,`, `PgDn full pane` or a label with "again". A bare key cap with no label is a key named in running text.\n';
 for(const g of Object.keys(by).sort()){md+=`\n## ${g}\n\n| Key cap | Label | Pages |\n|---|---|---|\n`+Object.values(by[g]).sort((a,b)=>a.k.localeCompare(b.k)||a.l.localeCompare(b.l)).map(o=>`| \`${o.k}\` | ${o.l.replace(/\|/g,'/')} | ${[...o.p].join(' ')} |`).join('\n')+'\n'}
 fs.writeFileSync(path.join(D,'keys.md'),md)}
// ---------- write + render: see render.cjs (checks on every page; only changed or new pages are written).
require('./render.cjs')({D,pages,COUNTS,statsFile:'stats.md',countsFile:'counts.md',countKeys:['total','ask','stuck','pr','run','config','neil','mov','rev','quiet','sessions','onstage','shown','rest','hidden']});
