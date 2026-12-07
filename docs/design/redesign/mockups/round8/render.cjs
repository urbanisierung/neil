// Round 8 runner shared by build.cjs and build-cloud.cjs.
// - every page is checked in Chromium (all checks below), but a page is WRITTEN (html, Chrome PNG, Blitz PNG) only when its html differs
//   from the LATEST EARLIER version (../round7/<name>.html, else ../round6/<name>.html; css href normalised) or is new. An unchanged page is listed in unchanged.md.
// - no light renders, no blitz-light. PNGs are quantised afterwards by quantise.py (64 colours).
const fs=require('fs'),path=require('path'),os=require('os');
module.exports=async function run(o){
 const {chromium}=require('playwright');const {D,pages,COUNTS,statsFile,countsFile,countKeys}=o;
 const only=process.argv[2];const SHOT=path.resolve(D,'../../../../../tools/blitz-shot/target/release/blitz-shot');
 const haveBlitz=fs.existsSync(SHOT)&&!process.env.NO_BLITZ;const R6=path.resolve(D,'../round6'),R7=path.resolve(D,'../round7');
 const TMP=fs.mkdtempSync(path.join(os.tmpdir(),'r8-'));for(const c of ['stage.css','cloud.css'])fs.copyFileSync(path.join(D,c),path.join(TMP,c));
 fs.mkdirSync(path.join(D,'blitz'),{recursive:true});
 const norm=h=>h.replace(/href="(stage|cloud)\.css"/,'href="CSS"');
 const b=await chromium.launch();let bad=0;const tab=[],same=[],wrote=[],LATEST={};
 for(const [name,p] of Object.entries(pages)){if(only&&!name.includes(only))continue;
  const r7=path.join(R7,name+'.html'),r6=path.join(R6,name+'.html'),prev=fs.existsSync(r7)?r7:r6,prevDir=fs.existsSync(r7)?'round7':'round6';const unchanged=fs.existsSync(prev)&&norm(fs.readFileSync(prev,'utf8'))===norm(p.html);if(unchanged)LATEST[name]=prevDir;else LATEST[name]='round8';
  const file=path.join(unchanged?TMP:D,name+'.html');fs.writeFileSync(file,p.html);
  const pg=await b.newPage({viewport:{width:p.w*p.zoom,height:p.h*p.zoom},deviceScaleFactor:1});await pg.goto('file://'+file);
  const st=await pg.evaluate(name=>{let small=0;const over=[],long=[],cells=[],word=[],keys=[],ago=[],bank=[],norel=[],locked=[],marks=[],lineBad=[];
   for(const e of document.querySelectorAll('.app *')){const s=getComputedStyle(e);const own=[...e.childNodes].some(c=>c.nodeType==3&&c.textContent.trim());
    if(own&&parseFloat(s.fontSize)<11)small++;
    if(own&&e.style.width&&e.scrollWidth>e.clientWidth+1&&s.overflow!='hidden')cells.push(e.textContent.trim().slice(0,24)+' '+e.scrollWidth+'>'+e.clientWidth);
    if(own&&s.whiteSpace=='normal'&&s.display!='inline'&&!e.closest('.term')){const tw=document.createTreeWalker(e,NodeFilter.SHOW_TEXT),r=document.createRange(),ys=[];let t;
     while(t=tw.nextNode())for(let i=0;i<t.length;i++){r.setStart(t,i);r.setEnd(t,i+1);const q=r.getClientRects()[0];if(q&&q.width)ys.push(q.top+q.height/2)}
     ys.sort((a,c)=>a-c);let mx=0,run=0,last=-99;for(const y of ys){if(y-last>8){run=0}run++;last=y;mx=Math.max(mx,run)}
     if(mx>110)long.push(mx+' chars: '+e.textContent.trim().slice(0,30))}}
   for(const e of document.querySelectorAll('.line,.acts,.phead,.strip,.pnh,.lhead'))if(e.scrollWidth>e.clientWidth+1)over.push(e.className+' '+e.scrollWidth+'>'+e.clientWidth);
   const txt=document.querySelector('.app').textContent;const one=/\b1 asks\b/.test(txt);
   for(const k of document.querySelectorAll('.app kbd')){const t=k.textContent.trim();if(['z','m','p'].includes(t))bank.push(t)}
   for(const w of document.querySelectorAll('.watched')){const mm=w.textContent.match(/\b(live|tail|terminal)\b/i);if(mm)word.push(mm[0]+' in '+w.textContent.slice(Math.max(0,mm.index-20),mm.index+20));
    for(const k of w.querySelectorAll('kbd')){const t=k.textContent.trim();if(k.closest('.runcard'))continue;if(['y','n','i','t','f','b','g','x','o','Shift+X'].includes(t))keys.push(t)}
    // H2 (round 8): the check is per row. A row has a source (data-src); each polled source (cloud, github) of a block's rows is named in the block head with an age.
    for(const blk of w.querySelectorAll('.blk')){const cap=((blk.querySelector('.cap')||{}).textContent||'').trim(),head=blk.firstElementChild?[...blk.firstElementChild.children].filter(c=>!c.classList.contains('cap')).map(c=>c.textContent).join(' '):'';
     if(['Changed','Commits','Checks','Facts','Activity'].includes(cap))for(const r of blk.querySelectorAll('.tr,.hrow'))if(!['cloud','github','neil'].includes(r.dataset.src||''))ago.push(cap+': row without a source: '+r.textContent.trim().slice(0,30));
     const ss=[...new Set([...blk.querySelectorAll('[data-src]')].map(r=>r.dataset.src))];
     for(const x of ss){if(!['cloud','github','neil'].includes(x))ago.push(cap+': bad source '+x);else if(x!='neil'&&!new RegExp('(^|[^a-z])'+x+' \\d+[smhd] ago').test(head))ago.push(cap+': head lacks "'+x+' <age> ago": '+head.trim().slice(0,50))}}}
   // H1: a pane without a related object has no Shift+O cap. The marker (.norel) comes from the data flag that prints "PR none yet"; here the page is checked against both.
   for(const b of document.querySelectorAll('.blk')){if(((b.querySelector('.cap')||{}).textContent||'').trim()!='Facts')continue;
    for(const r of b.querySelectorAll('.hrow,.kv')){const c=[...r.children];if(c.length>1&&c[0].textContent.trim()=='PR'&&/^none/.test(c[1].textContent.trim())){const pane=b.closest('.stage,.pane');if(!pane||!pane.classList.contains('norel'))norel.push('pane with "PR none" lacks the norel marker')}}}
   for(const p of document.querySelectorAll('.norel'))for(const k of p.querySelectorAll('kbd'))if(k.textContent.trim()=='Shift+O')norel.push('Shift+O in a pane with no related object');
   // H3: a locked pane draws three caps only.
   for(const p of document.querySelectorAll('.locked'))for(const k of p.querySelectorAll('kbd'))if(!['Esc','Ctrl+Z','Ctrl+Shift+Space'].includes(k.textContent.trim()))locked.push(k.textContent.trim());
   // H4: in a lens with marked rows, Shift+Right is not drawn and Shift+Down / Shift+Up say "extend", never snooze, pin or mute.
   if(document.querySelector('.lbody .cb.on'))for(const a of document.querySelectorAll('.acts')){const ks=[...a.querySelectorAll('kbd')].map(k=>k.textContent.trim());
    if(ks.includes('Shift+Right'))marks.push('Shift+Right with marks set');
    for(const g of a.querySelectorAll('.kl'))if([...g.querySelectorAll('kbd')].some(k=>/^Shift\+(Down|Up)$/.test(k.textContent.trim()))&&/snooze|pin|mute/i.test(g.textContent.replace(/Shift\+(Down|Up)/g,'')))marks.push('Shift+arrow chip says '+g.textContent.trim());
    if(ks.includes('Space')){const ext=[...a.querySelectorAll('.kl')].some(g=>{const t=[...g.querySelectorAll('kbd')].map(k=>k.textContent.trim());return t.includes('Shift+Down')&&t.includes('Shift+Up')&&/extend/.test(g.textContent)});
     if(!ext)marks.push('no "Shift+Down Shift+Up extend" chip');if(!/snooze, pin, mute \d+…/.test(a.textContent))marks.push('no "snooze, pin, mute n…" chip on .')}}
   // H2: the compact Line never writes "other"; every full window has a Line.
   const ln=document.querySelector('.line');if(ln&&/\bother\b/.test(ln.textContent))lineBad.push('the word other in the Line');
   if(!ln&&!/^(09|44)-/.test(name))lineBad.push('no Line');
   for(const l of document.querySelectorAll('.line'))if(!l.closest('.app'))lineBad.push('Line outside .app');
   return {nodes:document.querySelectorAll('.app *').length,small,over,long,cells,one,word,keys,ago,bank,norel,locked,marks,lineBad}},name);
  const fails=[st.small?'TEXT<11: '+st.small:'',st.over.length?'OVERFLOW '+st.over.join(' | '):'',st.long.length?'LINE>110 '+st.long.join(' | '):'',st.cells.length?'CELL '+st.cells.join(' | '):'',st.one?'"1 asks"':'',st.word.length?'WATCHED WORD '+st.word.join(' | '):'',st.keys.length?'WATCHED KEY '+st.keys.join(','):'',st.ago.length?'SOURCE AGE '+st.ago.join(' | '):'',st.norel.length?'NO RELATED OBJECT '+st.norel.join(' | '):'',st.locked.length?'LOCKED PANE CAP '+st.locked.join(','):'',st.marks.length?'MARKS '+st.marks.join(' | '):'',st.lineBad.length?'LINE '+st.lineBad.join(' | '):'',st.bank.length?'KEY z/m/p '+st.bank.join(','):''].filter(Boolean);
  if(fails.length)bad++;
  let bz='';
  if(unchanged){same.push(name);for(const f of [name+'.html',name+'.png','blitz/'+name+'.png'])fs.rmSync(path.join(D,f),{force:true});await pg.close()}
  else{await pg.screenshot({path:path.join(D,name+'.png')});await pg.close();wrote.push(name);
   if(haveBlitz){const {execFileSync}=require('child_process');bz=execFileSync(SHOT,[file,path.join(D,'blitz',name+'.png'),'--width',String(p.w*p.zoom),'--height',String(p.h*p.zoom),'--dark'],{encoding:'utf8'}).trim()}
   const g=k=>(bz.match(new RegExp(k+'=([0-9.]+)'))||[])[1]||'';
   tab.push(`| ${name} | ${p.w} × ${p.h}${p.zoom>1?' × '+p.zoom:''} | ${st.nodes} | ${g('nodes')} | ${g('layout_ms')} | ${g('paint_ms')} |`)}
  console.log(unchanged?'same   ':'WRITE  ',name,p.w+'x'+p.h,'elements',st.nodes,bz,fails.join('  '))}
 await b.close();fs.rmSync(TMP,{recursive:true,force:true});
 if(!only){
  fs.writeFileSync(path.join(D,statsFile),'Written pages only (a page that equals round 6 is in unchanged.md).\n\n| Page | Size | Elements (Chrome) | Nodes (Blitz) | Layout ms | Paint ms |\n|---|---|---|---|---|---|\n'+tab.join('\n')+'\n');
  fs.writeFileSync(path.join(D,countsFile),'| Page | '+countKeys.join(' | ')+' |\n|---|'+countKeys.map(()=>'---').join('|')+'|\n'+Object.entries(COUNTS).map(([k,r])=>`| ${k} | `+countKeys.map(x=>x in r?r[x]:'').join(' | ')+' |').join('\n')+'\n');
  // unchanged.md: this script owns the pages of its own list; the other script's lines stay.
  const uf=path.join(D,'unchanged.md');let keep=[];try{keep=fs.readFileSync(uf,'utf8').split('\n').filter(l=>l.startsWith('- ')&&!Object.keys(pages).some(n=>l.startsWith('- '+n+' ')))}catch(e){}
  const lines=[...keep,...same.map(n=>`- ${n} → see ../${LATEST[n]}/${n}.png`)].sort();
  fs.writeFileSync(uf,'# Pages that are identical to their latest earlier version\n\nNot written again, to keep the repository small. Open the file the pointer names (round 7, else round 6).\n\n'+lines.join('\n')+'\n')}
 console.log('written',wrote.length,'unchanged',same.length);
 if(bad){console.error(bad+' page(s) fail a check');process.exit(1)}};
