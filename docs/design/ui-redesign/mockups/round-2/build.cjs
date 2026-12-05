// Generates the static round-2 mockups (HTML) and renders PNGs. node build.cjs
const fs=require('fs'),path=require('path');const D=__dirname;
const m=(c)=>`<div class="m ${c}"></div>`;
const kbd=k=>`<kbd>${k}</kbd>`;
const btn=(k,l,p)=>`<div class="btn row ${p?'p':''}">${kbd(k)}<span>${l}</span></div>`;
// rail rows. o: {m,title,age,sub,sel,ind,un,pr,hot,q}
const row=o=>{const two=o.sub!=null;const ind='<div class="ind"></div>'.repeat(o.ind||0);
 const t=`<div class="t ${o.hot?'hot':''} ${o.q?'q':''}">${o.title}</div>`;
 const right=`${o.un?`<div class="un">${o.un}</div>`:''}${o.pr?`<div class="pr ${o.pr}"></div>`:''}<div class="age">${o.age||''}</div>`;
 return two?`<div class="r2 row ${o.sel?'sel':''}">${ind}${m(o.m)}<div class="col grow"><div class="row" style="gap:8px">${t}${right}</div><div class="sub">${o.sub}</div></div></div>`
 :`<div class="r1 row ${o.sel?'sel':''}">${ind}${m(o.m)}${t}${right}</div>`};
const fold=(txt,sel,ind)=>`<div class="r1 row foldrow ${sel?'sel':''}">${'<div class="ind"></div>'.repeat(ind||0)}${m('ring')}<div class="t">${txt}</div><div class="age">▸</div></div>`;
const sec=(name,n,cls)=>`<div class="sec row att"><span class="cap ${cls||''}">${name}</span><span class="xs faint">${n}</span></div>`;
const grp=(name,sum,bar,open=true)=>`<div class="sec row"><span class="caret">${open?'▾':'▸'}</span><span class="b sm nw">${name}</span><span class="xs faint grow nw">${sum}</span><div class="gbar">${bar.map(([c,w])=>`<div style="width:${w}px;background:var(--${c})"></div>`).join('')}</div></div>`;
const seg=(on=4)=>`<div class="seg row">${[['m sq r','3'],['m sq y','2'],['m b','45'],['m g','6'],['','all 63']].map(([c,n],i)=>`<div class="s row ${i==on?'on':''}">${c?m(c.slice(2)):''}<span>${n}</span><span class="k">${(i+1)%5}</span></div>`).join('')}</div>`;
function rail(sel,wide){const S=k=>sel===k;const L=wide?1:0;return `
<div class="rhead row"><span class="cap grow">SESSIONS</span><span class="xs faint">local 9 · cloud 54</span>${kbd('/')}</div>${seg()}
${sec('NEEDS YOU','3 · oldest 12m','red')}
${row({m:'sq r',hot:1,title:'Dark mode',age:'12m',sub:'asks: Which palette for the charts?'+(L?' · acme/web':''),sel:S('ask'),un:2})}
${row({m:'sq r',hot:1,title:'Rotate auth tokens',age:'4m',sub:'asks: Drop the legacy token table?'+(L?' · acme/api':'')})}
${row({m:'sq r',hot:1,title:'Bump dependencies',age:'1m',sub:'permission: run npm audit fix'+(L?' · acme/web':'')})}
${sec('STUCK','2','yel')}
${row({m:'sq y',hot:1,title:'Paginate list endpoints',age:'7m',pr:'bad',sub:'CI failed: test (ubuntu) · #479',sel:S('ci')})}
${row({m:'sq y',hot:1,title:'Fix flaky upload test',age:'2h',sub:'no output for 2h · local'})}
${fold('45 ready for review · oldest 3d',S('ready'))}
${grp('acme/api','4 moving · 9 quiet',[['green',14],['blue',10],['grey',24]])}
${row({m:'g',title:'Split the router module',age:'30m',sel:S('term')})}
${row({m:'ring',title:'Fix the import paths',age:'3m',ind:1,sel:S('brief'),un:S('brief')?0:1})}
${row({m:'g',title:'Port the router tests',age:'20m',ind:1})}
${row({m:'g',title:'Retry with jitter',age:'1h',pr:'run'})}
${row({m:'g',title:'Add token expiry tests',age:'25s'})}
${fold('9 quiet · newest 2d',S('fold'))}
${grp('acme/web','2 moving · 14 quiet',[['green',6],['blue',20],['grey',22]])}
${row({m:'g',title:'Announce the release',age:'15m'})}
${row({m:'g',title:'Check release links',age:'10m',ind:1})}
${fold('14 quiet · newest 6h')}
${grp('acme/infra','12 quiet',[['grey',48]],false)}
${grp('acme/docs','8 quiet · 1 done',[['grey',48]],false)}
${grp('scratch (local)','3 quiet',[['grey',48]],false)}
<div class="more row">all 63 shown as 18 rows · 51 folded</div>`}
const top=`<div class="top row"><span class="brand">Neil</span>
<div class="tab row on"><span class="n">1</span>Sessions<div class="badge r">3</div></div><div class="tab row"><span class="n">2</span>PRs<div class="badge b">45</div></div><div class="tab row"><span class="n">3</span>Feed</div><div class="tab row"><span class="n">4</span>Ledger</div><div class="tab row"><span class="n">5</span>Diary</div><div class="tab row"><span class="n">6</span>Settings</div>
<div class="grow"></div><div class="prof row"><span class="b">Work</span><span class="faint">▾</span><span class="faint">5h</span><div class="meter"><div style="width:62%"></div></div><span>62%</span><span class="faint">7d</span><div class="meter"><div style="width:31%"></div></div><span>31%</span></div></div>`;
const foot=(hints,sync='<span class="grn">●</span> cloud 40s · GitHub 12s')=>`<div class="foot row"><span class="mode">NORMAL</span>${hints.map(([k,l])=>`<span>${kbd(k)} ${l}</span>`).join('')}<div class="grow"></div><span>${sync}</span></div>`;
const hdr=(mark,title,chip,meta)=>`<div class="hdr row">${m(mark)}<span class="ttl">${title}</span>${chip}<div class="grow"></div><span class="sm faint nw">${meta}</span></div>`;
const card=(cap,body,cls='')=>`<div class="card col ${cls}"><span class="cap">${cap}</span>${body}</div>`;
const kv=(k,v)=>`<div class="kv row"><span class="k">${k}</span><span class="nw">${v}</span></div>`;
const ih=t=>`<div class="cap ih">${t}</div>`;
const commits=n=>[['3m','Fix the import paths','a41c9e2'],['21m','Move router tests next to the module','77b0d13'],['48m','Split router into read and write','c19e4aa'],['1h','Add module skeleton','0e5f7b1'],['1h','Extract route table type','5d2a990'],['2h','Add failing test for nested routes','b7c3e10']].slice(0,n).map(([a,s,h])=>`<div class="ln row"><span class="w40 faint xs">${a}</span><span class="grow nw">${s}</span><span class="mono xs faint">${h}</span></div>`).join('');
const facts=ih('SAME BRANCH')+row({m:'g',title:'Split the router module',age:'30m'}).replace('padding','x')+row({m:'g',title:'Port the router tests',age:'20m'})+ih('FACTS')+kv('Branch','claude/split-router')+kv('Started','Thu 14:02')+kv('Profile','Work')+kv('Tokens','unknown (cloud)')+kv('Note','<span class="faint">e to add</span>')+ih('TIMELINE')+kv('3m','12 pushes since Thu 14:02')+kv('Thu','discovered');
const more=`<div class="row" style="gap:6px;margin-top:12px;flex-wrap:wrap">${btn('p','pin')}${btn('z','snooze')}${btn('.','more')}</div>`;

// ---------- center states
const brief=(wide)=>{const recap=card('RECAP · from claude.ai','<div class="dim">Split the router into a read and a write module; tests moved next to the code.</div><div class="dim">Open: update the docs table. No question pending.</div>');
 const com=card('COMMITS · 12 on claude/split-router',commits(6)+`<div class="ln row faint xs">6 more · ${kbd('o')} open branch on GitHub</div>`);
 return hdr('ring','Fix the import paths','<span class="chip">quiet 15m</span>','acme/api · cloud · watch-only · as of 40s')+`<div class="pad col">
<div class="verdict">Quiet for 15 min after 12 commits. No pull request yet.</div>
<div class="row" style="gap:8px">${btn('Enter','create PR…',1)}${btn('Shift+O','open on claude.ai')}${btn('Shift+D','attach here')}${btn('a','archive')}</div>
${wide?`<div class="row" style="gap:12px;align-items:flex-start"><div class="col grow" style="gap:12px">${com}</div><div class="col grow" style="gap:12px">${recap}</div></div>`:recap+com}</div>`};
const briefInsp=ih('PULL REQUEST')+`<div class="sm dim">None. Branch is 12 ahead of main.</div>`+facts+more;

const ask=hdr('sq r','Dark mode','<span class="chip r">asks · waiting 12m</span>','acme/web · cloud · #91 · as of 8s')+`<div class="pad col">
${card('QUESTION · 12m ago',`<div class="q">Which palette should the charts use in dark mode? The brand palette fails contrast on two series.</div>
<div class="col" style="gap:6px;margin-top:4px"><div class="opt row">${kbd('1')}<span class="grow">Use the validated default palette</span><span class="xs faint">recommended</span></div><div class="opt row">${kbd('2')}<span>Keep brand colours, lighten the two failing series</span></div><div class="opt row">${kbd('i')}<span class="faint">Type another answer…</span></div></div>`,'r')}
<div class="row" style="gap:8px">${btn('Enter','answer 1',1)}${btn('Shift+O','answer on claude.ai')}${btn('z','snooze 1h')}${btn('g','next: Rotate auth tokens')}</div>
${card('BEFORE IT ASKED','<div class="ln row"><span class="w40 faint xs">13m</span><span class="grow nw dim">Ran contrast check: 2 of 8 series under 3:1</span></div><div class="ln row"><span class="w40 faint xs">15m</span><span class="grow nw dim">Pushed “Add dark tokens for charts”</span><span class="mono xs faint">9ae1f02</span></div><div class="ln row"><span class="w40 faint xs">31m</span><span class="grow nw dim">Opened PR #91 “Dark mode”</span></div>')}</div>`;
const askInsp=ih('PULL REQUEST')+`<div class="b sm">#91 Dark mode</div><div class="steps row" style="margin:6px 0"><div class="step ok"></div><div class="step ok"></div><div class="step now"></div><div class="step"></div></div><div class="xs faint">draft · checks 6/6 ok · +412 −88 · 14 files</div>`+ih('FACTS')+kv('Branch','claude/dark-mode')+kv('Started','today 09:12')+kv('Profile','Work')+kv('Asked','3 times, median wait 6m')+ih('TIMELINE')+kv('12m','asked')+kv('31m','PR #91 opened')+kv('2h','7 pushes')+more;

const ci=hdr('sq y','Paginate list endpoints','<span class="chip y">CI failed 7m</span>','acme/api · cloud · #479 · as of 12s')+`<div class="pad col">
<div class="verdict">1 of 5 checks failed on #479. The session is idle and does not know.</div>
<div class="row" style="gap:8px">${btn('Enter','fix CI: send the log to the session',1)}${btn('o','open PR')}${btn('Shift+O','claude.ai')}${btn('g','next')}</div>
${card('CHECKS · #479 Paginate list endpoints',`<div class="ln row"><div class="pr bad"></div><span class="grow b">test (ubuntu)</span><span class="xs faint">failed · 4m 12s</span></div>
<div class="col mono xs" style="background:var(--bg);border-radius:4px;padding:8px;gap:2px;color:var(--redfg)"><span>FAIL tests/list.spec.ts &gt; cursor &gt; returns next page</span><span class="dim">  expected 50 items, received 49 (off by one at page edge)</span></div>
<div class="ln row"><div class="pr ok"></div><span class="grow dim">test (macos)</span><span class="xs faint">ok · 5m 02s</span></div><div class="ln row"><div class="pr ok"></div><span class="grow dim">lint</span><span class="xs faint">ok · 41s</span></div><div class="ln row"><div class="pr ok"></div><span class="grow dim">build · docs</span><span class="xs faint">2 ok</span></div>`,'y')}
${card('COMMITS · 5 on claude/paginate',commits(3))}</div>`;
const ciInsp=ih('PULL REQUEST')+`<div class="b sm">#479 Paginate list endpoints</div><div class="steps row" style="margin:6px 0"><div class="step ok"></div><div class="step bad"></div><div class="step"></div><div class="step"></div></div><div class="xs faint">open · review not requested · +230 −41 · 6 files</div>`+ih('FACTS')+kv('Branch','claude/paginate')+kv('Started','today 10:40')+kv('Profile','Work')+ih('TIMELINE')+kv('7m','CI failed: test (ubuntu)')+kv('11m','PR #479 opened')+kv('1h','5 pushes')+more;

const trow=(t,b,a,p,mk)=>`<div class="ln row"><span class="xs faint" style="width:14px">${mk?'✕':''}</span>${m('ring')}<span class="grow nw ${mk?'':'dim'}">${t}</span><span class="w140 nw xs faint mono">${b}</span><span class="w90 nw xs faint">${p}</span><span class="w40 ra xs faint">${a}</span></div>`;
const table=hdr('ring','9 quiet in acme/api','<span class="chip">nothing changed since you looked</span>','newest 2d · oldest 9d')+`<div class="pad col">
<div class="verdict">9 sessions, 8 safe to archive. 1 has an open PR.</div>
<div class="row" style="gap:8px">${btn('a','archive 8',1)}${btn('m','mute all')}${btn('x','mark rows')}${btn('l','unfold in rail')}</div>
${card('SESSIONS',`<div class="ln row cap"><span style="width:14px"></span><span style="width:8px"></span><span class="grow">TITLE</span><span class="w140">BRANCH</span><span class="w90">PR</span><span class="w40 ra">AGE</span></div>`+[['Cap the backoff at 30 s','claude/retry-cap','—','2d'],['Update the retry docs','claude/retry-docs','#471 merged','2d'],['Remove dead feature flags','claude/flags','—','3d'],['Rename the queue config keys','claude/queue-keys','#466 open','4d',1],['Add request id to logs','claude/req-id','#460 merged','5d'],['Try zstd for snapshots','claude/zstd','—','6d'],['Sort imports in api/','claude/imports','#452 merged','7d'],['Draft the error catalogue','claude/errors','—','9d'],['Spike: streaming list','claude/stream','—','9d']].map(r=>trow(r[0],r[1],r[3],r[2],0)).join(''))}
<div class="sm yel">Skipped by archive: “Rename the queue config keys” has an open PR (#466).</div></div>`;
const tableInsp=ih('SELECTION')+kv('Sessions','9')+kv('Where','cloud 9')+kv('PRs','3 merged · 1 open · 5 none')+kv('Last seen','you opened 4 of 9')+ih('WHY FOLDED')+`<div class="sm dim" style="line-height:1.5">Quiet or done, and nothing changed since you last selected them (or since discovery). A new push, question or CI result unfolds the row.</div>`;

const term=hdr('g','Split the router module','<span class="chip">working 25s</span>','acme/api · local · claude/split-router · ctx 41%')+`<div class="term col"><span class="dim">● Edit src/router/write.rs</span><span>  ⎿ Updated 3 call sites</span><span class="dim">● Bash(cargo test -p api router::)</span><span>  ⎿ running 42 tests</span><span>     test router::read::nested ... ok</span><span>     test router::write::conflict ... ok</span><span>     test result: ok. 42 passed; 0 failed</span><span class="dim">● 2 subagents running: Explore (3m), Port the router tests (20m)</span><span>&nbsp;</span><span>✻ Moving the route table type… (25s · esc to interrupt)</span></div>`;
const termInsp=ih('VITALS')+kv('Context','41% · compacts at 80%')+kv('Tokens','182k in · 24k out')+kv('Tools','Edit 14 · Bash 9 · Read 31')+ih('PULL REQUEST')+`<div class="sm dim">None. ${kbd('Shift+R')} create when done.</div>`+ih('SUBAGENTS')+row({m:'g',title:'Explore',age:'3m'})+row({m:'ring',title:'Plan · done',age:'31m'})+ih('SAME BRANCH')+row({m:'ring',title:'Fix the import paths · cloud',age:'3m'})+row({m:'g',title:'Port the router tests · cloud',age:'20m'})+ih('TIMELINE')+kv('25s','working')+kv('31m','answered: yes, split it')+kv('34m','asked')+kv('1h','started')+ih('FACTS')+kv('Directory','~/src/api')+kv('Profile','Work')+kv('Agent','claude')+more;

const H1=[['j/k','move'],['Enter','primary action'],['g','next needs-you'],['1-4','bucket'],['/','filter'],['.','actions'],['?','help']];
function page(name,W,Hh,rw,iw,sel,center,insp,hints=H1,sync){const html=`<!doctype html><meta charset="utf-8"><title>${name}</title><link rel="stylesheet" href="style.css">
<div class="app" style="width:${W}px;height:${Hh}px">${top}<div class="body"><div class="left" style="width:${rw}px">${rail(sel,rw>=340)}</div><div class="center">${center}</div><div class="right" style="width:${iw}px">${insp}</div></div>${foot(hints,sync)}</div>`;fs.writeFileSync(path.join(D,name+'.html'),html);return [name,W,Hh]}
const pages=[
 page('01-cloud-brief-1280',1280,800,300,280,'brief',brief(false),briefInsp),
 page('02-cloud-brief-1920',1920,1080,360,340,'brief',brief(true),briefInsp),
 page('03-cloud-asks-1280',1280,800,300,280,'ask',ask,askInsp,[['1/2','answer'],['i','type answer'],['g','next needs-you'],['z','snooze'],['Shift+O','claude.ai'],['?','help']]),
 page('04-ci-failed-1280',1280,800,300,280,'ci',ci,ciInsp),
 page('05-fold-table-1280',1280,800,300,280,'fold',table,tableInsp,[['a','archive 8'],['x','mark'],['l','unfold'],['j/k','move'],['?','help']]),
 page('06-local-terminal-1920',1920,1080,360,340,'term',term,termInsp,[['t','type'],['i','line'],['/','commands'],['g','next needs-you'],['?','help']]),
];
// states sheet
const P=(label,w,h,inner)=>`<div class="col"><div class="plabel">${label}</div><div class="panel" style="width:${w}px;height:${h}px">${inner}</div></div>`;
const sk=(w)=>`<div class="r1 row"><div class="m" style="background:var(--bd)"></div><div class="sk" style="width:${w}px"></div></div>`;
const mid=(inner)=>`<div class="col grow" style="justify-content:center;align-items:center;gap:10px;padding:24px;text-align:center">${inner}</div>`;
const sheet=`<!doctype html><meta charset="utf-8"><title>07-states</title><link rel="stylesheet" href="style.css"><div class="sheet" style="width:1280px">
${P('Rail · first board read (under 100 ms normally; skeleton, never a spinner that blocks keys)',300,220,`<div class="rhead row"><span class="cap grow">SESSIONS</span><span class="xs faint">reading…</span></div>${sk(160)}${sk(120)}${sk(180)}${sk(90)}${sk(140)}`)}
${P('Rail · bucket empty (key 1)',300,220,`<div class="rhead row"><span class="cap grow">SESSIONS</span>${kbd('/')}</div>${seg(0).replace('<span>3</span>','<span>0</span>')}${mid(`<div class="b">Nothing needs you.</div><div class="sm faint">6 moving · 45 ready for review</div><div class="sm">${kbd('3')} review queue · ${kbd('0')} all</div>`)}`)}
${P('Rail · filter without match',300,220,`<div class="rhead row"><span class="cap grow">SESSIONS</span><span class="mono sm">/ routr</span></div>${mid(`<div class="b">No session matches “routr”.</div><div class="sm faint">Searched 63 titles, branches, repos.</div><div class="sm">${kbd('Esc')} clear · ${kbd('Ctrl+P')} search everything</div>`)}`)}
${P('Rail · cloud source in back-off (rows keep the last known state)',300,220,`<div class="rhead row"><span class="cap grow">SESSIONS</span><span class="xs yel">cloud 6m old</span></div>${seg()}${row({m:'g',title:'Announce the release',age:'21m'})}${row({m:'g',title:'Check release links',age:'16m'})}${fold('14 quiet · newest 6h')}<div class="more row yel">cloud: rate limited · next try in 40s</div>`)}
${P('Center · brief, detail still loading (board facts paint first; blocks keep their size)',600,250,hdr('ring','Fix the import paths','<span class="chip">quiet 15m</span>','acme/api · cloud')+`<div class="pad col"><div class="verdict">Quiet for 15 min after 12 commits. No pull request yet.</div>${card('COMMITS · 12',`<div class="ln row"><div class="sk w40"></div><div class="sk" style="width:260px"></div></div><div class="ln row"><div class="sk w40"></div><div class="sk" style="width:200px"></div></div><div class="ln row"><div class="sk w40"></div><div class="sk" style="width:300px"></div></div>`)}</div>`)}
${P('Center · brief, a block failed (other blocks stay; no modal)',600,250,hdr('ring','Fix the import paths','<span class="chip">quiet 15m</span>','acme/api · cloud · as of 6m')+`<div class="pad col"><div class="verdict">Quiet for 15 min after 12 commits. No pull request yet.</div>${card('COMMITS','<div class="sm yel">GitHub: 403 for acme/api (token lacks repo scope).</div><div class="sm faint">Last known: “Fix the import paths”, 3m before the last sync. '+kbd('Ctrl+,')+' Settings → Integrations</div>','y')}</div>`)}
${P('Center · no sessions at all (first run after setup)',600,250,mid(`<div class="verdict">No sessions yet.</div><div class="sm faint">Neil shows local sessions it starts and cloud sessions it discovers.</div><div class="row" style="gap:8px">${btn('Ctrl+K','new session',1)}${btn('Ctrl+P','try cloud discovery')}</div>`))}
${P('Center · app start with sessions: never empty. Selection = oldest “needs you”, else last selected',600,250,hdr('sq r','Dark mode','<span class="chip r">asks · waiting 12m</span>','acme/web · cloud · #91')+`<div class="pad col">${card('QUESTION · 12m ago','<div class="q">Which palette should the charts use in dark mode?</div>','r')}<div class="sm faint">Since you left (14h): 3 asked · 2 stuck · 11 PRs became ready · 9 finished. ${kbd('g')} steps through them.</div></div>`)}
</div>`;
fs.writeFileSync(path.join(D,'07-states.html'),sheet);
(async()=>{const {chromium}=require('playwright');const b=await chromium.launch();
 for(const [n,W,Hh] of pages){const p=await b.newPage({viewport:{width:W,height:Hh},deviceScaleFactor:1});await p.goto('file://'+path.join(D,n+'.html'));await p.screenshot({path:path.join(D,n+'.png')});await p.close()}
 const p=await b.newPage({viewport:{width:1280,height:900},deviceScaleFactor:1});await p.goto('file://'+path.join(D,'07-states.html'));await p.screenshot({path:path.join(D,'07-states.png'),fullPage:true});await b.close()})();
