// Generates the static round-3 mockups (HTML) and renders PNGs. node build.cjs
const fs=require('fs'),path=require('path');const D=__dirname;
const m=c=>`<div class="m ${c}"></div>`,kbd=k=>`<kbd>${k}</kbd>`;
const btn=(k,l,p)=>`<div class="btn row ${p?'p':''}">${kbd(k)}<span>${l}</span></div>`;
const ind=n=>'<div class="ind"></div>'.repeat(n||0);
// rail row. o: {m,title,age,sub,sel,ind,nu,pr,hot}
const row=o=>{const t=`<div class="t ${o.hot?'hot':''}">${o.title}</div>`;
 const r=`${o.nu?'<div class="nu"></div>':''}${o.pr?`<div class="pr ${o.pr}"></div>`:''}<div class="age">${o.age||''}</div>`;
 return o.sub!=null?`<div class="r2 row ${o.sel?'sel':''}">${m(o.m)}<div class="col grow"><div class="row" style="gap:8px">${t}${r}</div><div class="sub">${o.sub}</div></div></div>`
 :`<div class="r1 row ${o.sel?'sel':''}">${ind(o.ind)}${m(o.m)}${t}${r}</div>`};
// fold / more line: caret left = "opens", never a state mark
const fold=(txt,sel,n,mk)=>`<div class="r1 row foldrow ${sel?'sel':''}">${ind(n)}<span class="fc">▸</span>${mk?m(mk):''}<div class="t">${txt}</div></div>`;
const sec=(name,n,cls,sel)=>`<div class="sec row att ${sel?'r1 sel':''}"><span class="cap ${cls||''}">${name}</span><span class="xs faint">${n}</span></div>`;
const grp=(name,sum,open=true)=>`<div class="sec row"><span class="caret">${open?'▾':'▸'}</span><span class="b sm nw">${name}</span><span class="xs faint grow nw">${sum}</span></div>`;
const rhead=(t='63 · local 9 · cloud 54')=>`<div class="rhead row"><span class="cap grow">SESSIONS</span><span class="xs faint">${t}</span>${kbd('/')}</div>`;
function rail(sel){const S=k=>sel===k;return rhead()+`
${sec('NEEDS YOU','3 · oldest 12m','red')}
${row({m:'sq r',hot:1,title:'Dark mode',age:'12m',sub:'web · Which palette for the charts?',sel:S('ask')})}
${row({m:'sq r',hot:1,title:'Rotate auth tokens',age:'4m',sub:'api · Drop the legacy token table?',nu:1})}
${row({m:'sq r',hot:1,title:'Bump dependencies',age:'1m',sub:'web · permission: npm audit fix',nu:1})}
${sec('STUCK','2','yel')}
${row({m:'sq y',hot:1,title:'Paginate list endpoints',age:'7m',sub:'api · CI failed: test (ubuntu) · #479',sel:S('ci'),nu:!S('ci')})}
${row({m:'sq y',hot:1,title:'Fix flaky upload test',age:'2h',sub:'api · local · no output for 2h'})}
${fold('45 ready for review · oldest 3d',S('ready'),0,'b')}
${grp('acme/api','3 moving · 1 quiet · 9 folded')}
${row({m:'g',title:'Split the router module',age:'now',sel:S('term')})}
${row({m:'ring',title:'Fix the import paths',age:'18m',ind:1,sel:S('brief'),nu:!S('brief')})}
${row({m:'g',title:'Port the router tests',age:'6m',ind:1})}
${row({m:'g',title:'Retry with jitter',age:'2m',pr:'run'})}
${fold('9 quiet · newest 2d',S('fold'))}
${grp('acme/web','2 moving · 14 folded')}
${row({m:'g',title:'Announce the release',age:'9m'})}
${row({m:'g',title:'Check release links',age:'4m',ind:1})}
${fold('14 quiet · newest 6h')}
${grp('acme/infra','12 folded',false)}
${grp('acme/docs','9 folded',false)}
${grp('scratch (local)','3 folded',false)}
<div class="sp"></div><div class="more row">63 sessions as 15 rows · 47 folded</div>`}
// 200 sessions, 20 wait: attention budget = 60 % of the rail, groups collapse to headers
function railBig(sel){const S=k=>sel===k;const q=[['Dark mode','web · Which palette for the charts?','3h'],['Rotate auth tokens','api · Drop the legacy token table?','2h'],['Migrate cron to queues','infra · permission: terraform plan','1h'],['Bump dependencies','web · permission: npm audit fix','48m'],['Cache the search index','api · Evict by size or by age?','31m'],['Rework onboarding copy','docs · Keep the old screenshots?','22m']];
 return rhead('200 · local 14 · cloud 186')+sec('NEEDS YOU','20 · oldest 3h','red',S('needs'))+q.map(([t,s,a])=>row({m:'sq r',hot:1,title:t,sub:s,age:a})).join('')+fold('14 more wait for you')+sec('STUCK','6','yel')+row({m:'sq y',hot:1,title:'Paginate list endpoints',age:'7m',sub:'api · CI failed: test (ubuntu) · #479'})+row({m:'sq y',hot:1,title:'Fix flaky upload test',age:'2h',sub:'api · local · no output for 2h'})+fold('4 more stuck')+fold('71 ready for review · oldest 5d',0,0,'b')+[['acme/api','9 moving · 31 folded'],['acme/web','6 moving · 28 folded'],['acme/infra','2 moving · 19 folded'],['acme/docs','14 folded'],['acme/mobile','1 moving · 11 folded'],['acme/billing','8 folded'],['scratch (local)','3 folded']].map(([n,s])=>grp(n,s,false)).join('')+`<div class="sp"></div><div class="more row">200 sessions as 20 rows · 162 folded</div>`}
const top=`<div class="top row"><span class="brand">Neil</span>
<div class="tab row on"><span class="n">1</span>Sessions<div class="badge r">3</div></div><div class="tab row"><span class="n">2</span>PRs<div class="badge b">45</div></div><div class="tab row"><span class="n">3</span>Feed</div><div class="tab row"><span class="n">4</span>Ledger</div><div class="tab row"><span class="n">5</span>Diary</div><div class="tab row"><span class="n">6</span>Settings</div>
<div class="grow"></div><div class="prof row"><span class="b">Work</span><span class="faint">▾</span><span class="faint">5h</span><div class="meter"><div style="width:62%"></div></div><span>62%</span><span class="faint">7d</span><div class="meter"><div style="width:31%"></div></div><span>31%</span><div class="oth row"><span class="faint">Personal</span>${m('sq r')}<span class="b">2</span></div></div></div>`;
const foot=(hints,sync='<span class="grn">●</span> cloud 40s · GitHub 12s')=>`<div class="foot row"><span class="mode">NORMAL</span>${hints.map(([k,l])=>`<span>${kbd(k)} ${l}</span>`).join('')}<div class="grow"></div><span>${sync}</span></div>`;
const hdr=(mark,title,chip,meta)=>`<div class="hdr row">${m(mark)}<span class="ttl">${title}</span>${chip}<div class="grow"></div><span class="sm faint nw">${meta}</span></div>`;
const card=(cap,body,cls='')=>`<div class="card col ${cls}"><span class="cap">${cap}</span>${body}</div>`;
const kv=(k,v)=>`<div class="kv row"><span class="k">${k}</span><span class="nw">${v}</span></div>`;
const ih=t=>`<div class="cap ih">${t}</div>`;
const CM=[['18m','Fix the import paths','a41c9e2'],['36m','Move router tests next to the module','77b0d13'],['1h','Split router into read and write','c19e4aa'],['1h','Add module skeleton','0e5f7b1'],['2h','Extract route table type','5d2a990'],['2h','Add failing test for nested routes','b7c3e10'],['2h','Rename handler args','41d09ab'],['3h','Drop unused imports','e02c7f4'],['3h','Sketch the split','9b1d3c8']];
const commits=n=>CM.slice(0,n).map(([a,s,h])=>`<div class="ln row"><span class="w40 faint xs">${a}</span><span class="grow nw">${s}</span><span class="mono xs faint">${h}</span></div>`).join('');
const FL=[['src/router/write.rs',140,12],['src/router/read.rs',96,8],['src/router/mod.rs',22,68],['tests/router/nested.rs',31,0],['tests/router/write.rs',9,4],['src/lib.rs',3,22],['docs/routes.md',1,3],['Cargo.toml',2,0],['src/handlers/list.rs',6,3]];
const files=n=>FL.slice(0,n).map(([f,a,d])=>`<div class="ln row"><span class="grow nw mono xs dim">${f}</span><span class="w40 ra xs add">+${a}</span><span class="w40 ra xs del">−${d}</span></div>`).join('');
const more=`<div class="row" style="gap:6px;margin-top:12px">${btn('p','pin')}${btn('z','snooze')}${btn('.','all actions')}</div>`;
const same=ih('SAME BRANCH · 2')+row({m:'g',title:'Split the router module · local',age:'now'})+row({m:'g',title:'Port the router tests',age:'6m'});

// ---------- center
const brief=(wide,ctx)=>{const recap=card('RECAP · from claude.ai','<div class="dim">Split the router into a read and a write module; tests moved next to the code.</div><div class="dim">Open: update the docs table.</div>');
 const com=n=>card('COMMITS · 12',commits(n)+`<div class="ln row faint xs">${12-n} more · ${kbd('o')} branch on GitHub</div>`);
 const fil=n=>card('FILES · 9 changed against main',files(n)+(n<9?`<div class="ln row faint xs">${9-n} more</div>`:'')+`<div class="ln row xs"><span class="grow faint">total</span><span class="w40 ra add">+310</span><span class="w40 ra del">−120</span></div>`);
 return hdr('ring','Fix the import paths','<span class="chip">quiet 18m</span>','acme/api · cloud · watch-only')+(ctx?`<div class="ctx row"><span class="mono">claude/split-router</span><span>· started Thu 14:02 · 2 more on this branch · Work</span><div class="grow"></div>${kbd('.')}<span>all actions</span></div>`:'')+`<div class="pad col">
<div class="verdict">12 commits ahead of main, no pull request. Nothing waits for you.</div>
<div class="row" style="gap:8px">${btn('Enter','create PR…',1)}${btn('Shift+O','open on claude.ai')}${btn('Shift+D','run locally…')}${btn('a','archive')}</div>
${recap}${wide?`<div class="row" style="gap:12px;align-items:flex-start"><div class="col grow">${com(9)}</div><div class="col grow">${fil(9)}</div></div>`:com(5)+fil(5)}</div>`};
const briefInsp=same+ih('FACTS')+kv('Branch','claude/split-router')+kv('Started','Thu 14:02')+kv('Parent','Split the router module')+ih('TIMELINE')+kv('18m','last of 12 pushes')+kv('Thu','discovered, quiet')+more;

const ask=(armed)=>hdr('sq r','Dark mode','<span class="chip r">asks · 12m</span>','acme/web · cloud · #91')+`<div class="pad col">
${card('QUESTION',`<div class="q">Which palette should the charts use in dark mode? The brand palette fails contrast on two series.</div>
<div class="col" style="gap:6px;margin-top:4px"><div class="opt row ${armed?'arm':''}">${kbd('1')}<span class="grow">Use the validated default palette</span><span class="xs faint">${armed?'selected · not sent':'recommended'}</span></div><div class="opt row">${kbd('2')}<span>Keep brand colours, lighten the two failing series</span></div><div class="opt row">${kbd('i')}<span class="faint">Type another answer…</span></div></div>`,'r')}
<div class="row" style="gap:8px">${armed?btn('Enter','send “1”',1)+btn('Esc','cancel'):btn('Enter','select 1',1)}${btn('Shift+O','answer on claude.ai')}${btn('z','snooze 1h')}</div>
${card('BEFORE IT ASKED','<div class="ln row"><span class="w40 faint xs">13m</span><span class="grow nw dim">Ran contrast check: 2 of 8 series under 3:1</span></div><div class="ln row"><span class="w40 faint xs">15m</span><span class="grow nw dim">Pushed “Add dark tokens for charts”</span><span class="mono xs faint">9ae1f02</span></div><div class="ln row"><span class="w40 faint xs">31m</span><span class="grow nw dim">Opened PR #91 “Dark mode”</span></div>')}
<div class="sm faint">Next after this: Rotate auth tokens (4m) · Bump dependencies (1m)</div></div>`;
const askInsp=ih('PULL REQUEST')+`<div class="b sm">#91 Dark mode</div><div class="steps row" style="margin:6px 0"><div class="step ok"></div><div class="step ok"></div><div class="step now"></div><div class="step"></div></div><div class="xs faint">draft · checks 6/6 ok · +412 −88 · 14 files</div>`+ih('FACTS')+kv('Branch','claude/dark-mode')+kv('Started','today 09:12')+kv('Asked','3 times, median wait 6m')+ih('TIMELINE')+kv('12m','asked')+kv('31m','PR #91 opened')+kv('2h','7 pushes')+more;

const ci=hdr('sq y','Paginate list endpoints','<span class="chip y">CI failed 7m</span>','acme/api · cloud · #479')+`<div class="pad col">
<div class="verdict">1 of 5 checks failed on #479. The session is idle and does not know.</div>
<div class="row" style="gap:8px">${btn('Enter','fix CI…',1)}${btn('o','open PR')}${btn('Shift+O','open on claude.ai')}${btn('z','snooze')}</div>
${card('CHECKS',`<div class="ln row"><div class="pr bad"></div><span class="grow b">test (ubuntu)</span><span class="xs faint">failed · 4m 12s</span></div>
<div class="col mono xs" style="background:var(--bg);border-radius:4px;padding:8px;gap:2px;color:var(--redfg)"><span>FAIL tests/list.spec.ts &gt; cursor &gt; returns next page</span><span class="dim">  expected 50 items, received 49 (off by one at page edge)</span></div>
<div class="ln row"><div class="pr ok"></div><span class="grow dim">4 passed: test (macos), lint, build, docs</span><span class="xs faint">longest 5m 02s</span></div>`,'y')}
${card('FIX CI SENDS','<div class="dim sm">The failed check name, the 2 error lines above and the run link, as one message to this session. You confirm the text first.</div>')}
${card('COMMITS · 5',commits(3))}</div>`;
const ciInsp=ih('PULL REQUEST')+`<div class="b sm">#479 Paginate list endpoints</div><div class="steps row" style="margin:6px 0"><div class="step ok"></div><div class="step bad"></div><div class="step"></div><div class="step"></div></div><div class="xs faint">open · review not requested · +230 −41 · 6 files</div>`+ih('FACTS')+kv('Branch','claude/paginate')+kv('Started','today 10:40')+ih('TIMELINE')+kv('7m','CI failed: test (ubuntu)')+kv('11m','PR #479 opened')+kv('1h','5 pushes')+more;

const th=(cols)=>`<div class="ln row cap">${cols}</div>`;
const trow=(t,b,p,a,keep)=>`<div class="ln row"><div class="box ${keep?'':'on'}"></div><span class="grow nw ${keep?'':'dim'}">${t}</span>${keep?`<span class="tag">kept · ${keep}</span>`:''}<span class="w140 nw xs faint mono">${b}</span><span class="w90 nw xs faint">${p}</span><span class="w40 ra xs faint">${a}</span></div>`;
const table=hdr('ring','9 quiet in acme/api','<span class="chip">unchanged since you looked</span>','newest 2d · oldest 9d')+`<div class="pad col">
<div class="verdict">9 sessions, 8 safe to archive. 1 has an open PR.</div>
<div class="row" style="gap:8px">${btn('Enter','archive 8…',1)}${btn('m','mute 9')}${btn('l','unfold in the rail')}</div>
${card('SESSIONS · filled box = archive takes it',th(`<span style="width:10px"></span><span class="grow">TITLE</span><span class="w140">BRANCH</span><span class="w90">PR</span><span class="w40 ra">CHANGED</span>`)+[['Cap the backoff at 30 s','claude/retry-cap','none','2d'],['Update the retry docs','claude/retry-docs','#471 merged','2d'],['Remove dead feature flags','claude/flags','none','3d'],['Rename the queue config keys','claude/queue-keys','#466 open','4d','PR open'],['Add request id to logs','claude/req-id','#460 merged','5d'],['Try zstd for snapshots','claude/zstd','none','6d'],['Sort imports in api/','claude/imports','#452 merged','7d'],['Draft the error catalogue','claude/errors','none','9d'],['Spike: streaming list','claude/stream','none','9d']].map(r=>trow(...r)).join(''))}
<div class="sm faint">To change the set: ${kbd('l')} unfold, then ${kbd('x')} marks rows in the rail. This table follows the marks.</div></div>`;
const tableInsp=ih('SELECTION')+kv('Sessions','9 · all cloud')+kv('PRs','3 merged · 1 open · 5 none')+kv('Unpushed','none')+ih('WHY FOLDED')+`<div class="sm dim" style="line-height:1.5">Quiet, and nothing changed since you last looked. A push, question or CI result brings a row back with a blue dot.</div>`;

const PRS=[['Add request tracing','api','ok','+212 −40','3d'],['Paginate audit log','api','ok','+88 −12','3d'],['Dark tokens for tables','web','ok','+140 −61','2d'],['Retry uploads with jitter','api','bad','+64 −9','2d'],['Move cron to queues','infra','ok','+301 −220','2d'],['Document the rate limits','docs','ok','+48 −3','1d'],['Split billing webhooks','billing','run','+190 −77','1d'],['Lazy-load the chart bundle','web','ok','+35 −18','22h'],['Tighten token expiry','api','ok','+27 −14','20h'],['Remove legacy flags','web','bad','+12 −240','19h'],['Add health endpoint','infra','ok','+41 −0','17h'],['Fix timezone in exports','api','ok','+19 −6','15h'],['Cache search results','api','ok','+120 −33','11h'],['Onboarding copy pass','docs','ok','+66 −58','9h']];
const ready=hdr('b','45 ready for review','<span class="chip">oldest 3d</span>','5 repos · Work')+`<div class="pad col">
<div class="verdict">45 pull requests wait for your review. 38 green, 5 failing, 2 running.</div>
<div class="row" style="gap:8px">${btn('Enter','review in PRs, oldest first',1)}${btn('l','unfold in the rail')}</div>
${card('OLDEST FIRST',th(`<span style="width:8px"></span><span class="grow">TITLE</span><span class="w90">REPO</span><span class="w90 ra">SIZE</span><span class="w40 ra">READY</span>`)+PRS.map(([t,r,c,s,a])=>`<div class="ln row"><div class="pr ${c}"></div><span class="grow nw">${t}</span><span class="w90 nw xs faint">${r}</span><span class="w90 ra xs faint">${s}</span><span class="w40 ra xs faint">${a}</span></div>`).join('')+`<div class="ln row faint xs">31 more</div>`)}</div>`;
const readyInsp=ih('SELECTION')+kv('PRs','45')+kv('Checks','38 ok · 5 failed · 2 run')+kv('By repo','api 19 · web 14 · other 12')+kv('Size','median +70 −20')+ih('NOTE')+`<div class="sm dim" style="line-height:1.5">Sessions with a ready PR are listed here, not in their group. The PRs view is the place to review.</div>`;

const needs=hdr('sq r','20 wait for you','<span class="chip r">oldest 3h</span>','6 repos · Work')+`<div class="pad col">
<div class="verdict">20 sessions wait for you. 14 ask a question, 6 need a permission.</div>
<div class="row" style="gap:8px">${btn('Enter','go to the oldest',1)}${btn('g','step through')}${btn('z','snooze all 1h…')}</div>
${card('OLDEST FIRST',th(`<span style="width:8px"></span><span style="width:180px;flex:none">SESSION</span><span class="grow">WAITS FOR</span><span class="w64">REPO</span><span class="w40 ra">WAIT</span>`)+[['Dark mode','Which palette for the charts?','web','3h'],['Rotate auth tokens','Drop the legacy token table?','api','2h'],['Migrate cron to queues','permission: terraform plan','infra','1h'],['Bump dependencies','permission: npm audit fix','web','48m'],['Cache the search index','Evict by size or by age?','api','31m'],['Rework onboarding copy','Keep the old screenshots?','docs','22m'],['Split billing webhooks','permission: run db migration (dry run)','billing','19m'],['Tighten token expiry','Is 15 min right for refresh tokens?','api','15m'],['Lazy-load charts','permission: npm install','web','12m'],['Add health endpoint','Which port?','infra','9m'],['Fix timezone in exports','UTC or the account zone?','api','7m'],['Sort imports','permission: cargo fmt --all','api','5m'],['Trim the mobile bundle','Remove the legacy icon set?','mobile','4m'],['Paginate audit log','Cursor or offset?','api','2m']].map(([t,w,r,a])=>`<div class="ln row">${m('sq r')}<span class="nw b sm" style="width:180px;flex:none">${t}</span><span class="grow nw dim">${w}</span><span class="w64 nw xs faint">${r}</span><span class="w40 ra xs faint">${a}</span></div>`).join('')+`<div class="ln row faint xs">6 more</div>`)}</div>`;
const needsInsp=ih('SELECTION')+kv('Sessions','20')+kv('Kind','14 ask · 6 permission')+kv('Where','cloud 18 · local 2')+kv('Median','wait 14m')+ih('PERSONAL PROFILE')+kv('Waiting','2 · oldest 40m')+`<div class="row" style="margin-top:6px">${btn('Ctrl+Shift+P','switch profile')}</div>`;

const term=hdr('g','Split the router module','<span class="chip">working 25s</span>','acme/api · local · claude/split-router')+`<div class="term col"><span class="dim">● Edit src/router/write.rs</span><span>  ⎿ Updated 3 call sites</span><span class="dim">● Bash(cargo test -p api router::)</span><span>  ⎿ running 42 tests</span><span>     test router::read::nested ... ok</span><span>     test router::write::conflict ... ok</span><span>     test result: ok. 42 passed; 0 failed</span><span class="dim">● 2 subagents running: Explore (3m), Port the router tests (6m)</span><span>&nbsp;</span><span>✻ Moving the route table type… (25s · esc to interrupt)</span></div>`;
const termInsp=ih('VITALS')+kv('Context','41% · compacts at 80%')+kv('Tokens','182k in · 24k out')+kv('Tools','Edit 14 · Bash 9 · Read 31')+ih('SUBAGENTS · 1 running')+row({m:'g',title:'Explore',age:'3m'})+ih('SAME BRANCH · 2')+row({m:'ring',title:'Fix the import paths · cloud',age:'18m'})+row({m:'g',title:'Port the router tests · cloud',age:'6m'})+ih('TIMELINE')+kv('25s','working')+kv('31m','answered: yes, split it')+kv('34m','asked')+kv('1h','started')+ih('FACTS')+kv('Directory','~/src/api')+kv('Agent','claude')+more;

const H1=[['j/k','move'],['Enter','primary action'],['g','next that needs you'],['/','filter'],['.','all actions'],['?','help']];
function page(name,W,Hh,rw,iw,rl,center,insp,hints=H1,cls=''){let html=`<!doctype html><meta charset="utf-8"><title>${name}</title><link rel="stylesheet" href="style.css">
<div class="app ${cls}" style="width:${W}px;height:${Hh}px">${top}<div class="body"><div class="left" style="width:${rw}px">${rl}</div><div class="center">${center}</div>${iw?`<div class="right" style="width:${iw}px">${insp}</div>`:''}</div>${foot(hints)}</div>`;if(name.startsWith('08'))html=html.replace('badge r">3<','badge r">20<').replace('badge b">45<','badge b">71<');fs.writeFileSync(path.join(D,name+'.html'),html);return [name,W,Hh]}
const AH=[['1-9','select option'],['Enter','send selected'],['i','type answer'],['g','next that needs you'],['z','snooze'],['?','help']];
const pages=[
 page('01-cloud-brief-1280',1280,800,300,280,rail('brief'),brief(false),briefInsp),
 page('02-cloud-brief-1920',1920,1080,360,340,rail('brief'),brief(true),briefInsp),
 page('03-cloud-asks-armed-1280',1280,800,300,280,rail('ask'),ask(true),askInsp,AH),
 page('04-ci-failed-1280',1280,800,300,280,rail('ci'),ci,ciInsp),
 page('05-fold-table-1280',1280,800,300,280,rail('fold'),table,tableInsp,[['Enter','archive 8…'],['m','mute 9'],['l','unfold'],['j/k','move'],['?','help']]),
 page('06-local-terminal-1920',1920,1080,360,340,rail('term'),term,termInsp,[['Enter','focus terminal'],['i','line'],['g','next that needs you'],['.','all actions'],['?','help']]),
 page('07-ready-table-1280',1280,800,300,280,rail('ready'),ready,readyInsp,[['Enter','review in PRs'],['l','unfold'],['j/k','move'],['?','help']]),
 page('08-fleet-200-1280',1280,800,300,280,railBig('needs'),needs,needsInsp,[['Enter','oldest'],['g','step through'],['j/k','move'],['/','filter'],['?','help']]),
 page('09-cloud-brief-light-1280',1280,800,300,280,rail('brief'),brief(false),briefInsp,H1,'light'),
 page('10-cloud-brief-narrow-1024',1024,768,260,0,rail('brief'),brief(false,true),''),
];
// states sheet
const P=(label,w,h,inner)=>`<div class="col"><div class="plabel">${label}</div><div class="panel" style="width:${w}px;height:${h}px">${inner}</div></div>`;
const sk=w=>`<div class="r1 row"><div class="m" style="background:var(--bd)"></div><div class="sk" style="width:${w}px"></div></div>`;
const mid=inner=>`<div class="col grow" style="justify-content:center;align-items:center;gap:10px;padding:24px;text-align:center">${inner}</div>`;
const bh=(meta='acme/api · cloud · watch-only')=>hdr('ring','Fix the import paths','<span class="chip">quiet 18m</span>',meta);
const V='<div class="verdict">12 commits ahead of main, no pull request. Nothing waits for you.</div>';
const sheet=`<!doctype html><meta charset="utf-8"><title>11-states</title><link rel="stylesheet" href="style.css"><div class="sheet" style="width:1280px">
${P('Rail · first board read: skeleton, keys work',300,200,rhead('reading…').replace(kbd('/'),'')+sk(160)+sk(120)+sk(180)+sk(90))}
${P('Rail · nothing waits: the sections are not drawn',300,200,rhead('63 · local 9 · cloud 54')+fold('45 ready for review · oldest 3d',0,0,'b')+grp('acme/api','4 moving · 9 folded')+row({m:'g',title:'Split the router module',age:'now'})+row({m:'g',title:'Retry with jitter',age:'2m',pr:'run'})+fold('9 quiet · newest 2d'))}
${P('Rail · filter without match',300,200,`<div class="rhead row"><span class="cap grow">SESSIONS</span><span class="mono sm">/ routr</span></div>${mid(`<div class="b">No session matches “routr”.</div><div class="sm faint">Searched 63 titles, branches, repos.</div><div class="sm">${kbd('Esc')} clear · ${kbd('Ctrl+P')} search everything</div>`)}`)}
${P('Rail · cloud source in back-off: rows keep the last state',300,200,rhead('<span class="yel">cloud 6m old</span>')+row({m:'g',title:'Announce the release',age:'15m'})+row({m:'g',title:'Check release links',age:'10m',ind:1})+fold('14 quiet · newest 6h')+`<div class="sp"></div><div class="more row yel">cloud: rate limited · next try in 40s</div>`)}
${P('Center · brief, detail loading: header, verdict and actions paint from the board; blocks keep their size',610,250,bh()+`<div class="pad col">${V}${card('COMMITS · 12',`<div class="ln row"><div class="sk w40"></div><div class="sk" style="width:260px"></div></div><div class="ln row"><div class="sk w40"></div><div class="sk" style="width:200px"></div></div><div class="ln row"><div class="sk w40"></div><div class="sk" style="width:300px"></div></div>`)}</div>`)}
${P('Center · brief, one block failed: the others stay; header shows the age only when stale',610,250,bh('acme/api · cloud · watch-only · <span class="yel">as of 6m</span>')+`<div class="pad col">${V}${card('COMMITS AND FILES','<div class="sm yel">GitHub: 403 for acme/api (token lacks repo scope).</div><div class="sm faint">Last known: “Fix the import paths”, 18m before the last sync. '+kbd('Ctrl+,')+' Settings, Integrations</div>','y')}</div>`)}
${P('Center · question, nothing selected yet: Enter selects, it does not send',610,250,hdr('sq r','Dark mode','<span class="chip r">asks · 12m</span>','acme/web · cloud · #91')+`<div class="pad col">${card('QUESTION',`<div class="q">Which palette should the charts use in dark mode?</div><div class="opt row">${kbd('1')}<span class="grow">Use the validated default palette</span><span class="xs faint">recommended</span></div><div class="opt row">${kbd('2')}<span>Keep brand colours, lighten two series</span></div>`,'r')}<div class="row" style="gap:8px">${btn('Enter','select 1',1)}${btn('i','type answer')}${btn('Shift+O','answer on claude.ai')}</div></div>`)}
${P('Center · cloud question that Neil cannot answer (no channel): one honest primary',610,250,hdr('sq r','Rotate auth tokens','<span class="chip r">asks · 4m</span>','acme/api · cloud · watch-only')+`<div class="pad col">${card('QUESTION','<div class="q">Drop the legacy token table?</div><div class="sm faint">Neil sees the question but cannot send an answer to this session.</div>','r')}<div class="row" style="gap:8px">${btn('Enter','answer on claude.ai',1)}${btn('Shift+D','run locally…')}${btn('z','snooze 1h')}</div></div>`)}
${P('Center · app start with sessions: never empty. Selection = oldest that needs you, else last selected',610,200,hdr('sq r','Dark mode','<span class="chip r">asks · 12m</span>','acme/web · cloud · #91')+`<div class="pad col"><div class="sm faint">Since you left (14h): 3 asked · 2 stuck · 11 PRs became ready · 9 finished. ${kbd('g')} steps through them.</div>${card('QUESTION','<div class="q">Which palette should the charts use in dark mode?</div>','r')}</div>`)}
${P('Center · no sessions at all',610,200,mid(`<div class="verdict">No sessions yet.</div><div class="sm faint">Neil shows local sessions it starts and cloud sessions it discovers.</div><div class="row" style="gap:8px">${btn('Ctrl+K','new session',1)}${btn('Ctrl+P','try cloud discovery')}</div>`))}
</div>`;
fs.writeFileSync(path.join(D,'11-states.html'),sheet);
(async()=>{const {chromium}=require('playwright');const b=await chromium.launch();
 for(const [n,W,Hh] of pages){const p=await b.newPage({viewport:{width:W,height:Hh},deviceScaleFactor:1});await p.goto('file://'+path.join(D,n+'.html'));await p.screenshot({path:path.join(D,n+'.png')});await p.close()}
 const p=await b.newPage({viewport:{width:1280,height:900},deviceScaleFactor:1});await p.goto('file://'+path.join(D,'11-states.html'));await p.screenshot({path:path.join(D,'11-states.png'),fullPage:true});await b.close()})();
