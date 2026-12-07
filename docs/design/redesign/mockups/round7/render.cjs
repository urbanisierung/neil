// Round 7 runner shared by build.cjs and build-cloud.cjs.
// - every page is checked in Chromium (all checks below), but a page is WRITTEN (html, Chrome PNG, Blitz PNG) only when its html differs
//   from ../round6/<same name>.html (css href normalised) or is new. An unchanged page is listed in unchanged.md.
// - no light renders, no blitz-light. PNGs are quantised afterwards by quantise.py (64 colours).
const fs=require('fs'),path=require('path'),os=require('os');
module.exports=async function run(o){
 const {chromium}=require('playwright');const {D,pages,COUNTS,statsFile,countsFile,countKeys}=o;
 const only=process.argv[2];const SHOT=path.resolve(D,'../../../../../tools/blitz-shot/target/release/blitz-shot');
 const haveBlitz=fs.existsSync(SHOT)&&!process.env.NO_BLITZ;const R6=path.resolve(D,'../round6');
 const TMP=fs.mkdtempSync(path.join(os.tmpdir(),'r7-'));for(const c of ['stage.css','cloud.css'])fs.copyFileSync(path.join(D,c),path.join(TMP,c));
 fs.mkdirSync(path.join(D,'blitz'),{recursive:true});
 const norm=h=>h.replace(/href="(stage|cloud)\.css"/,'href="CSS"');
 const b=await chromium.launch();let bad=0;const tab=[],same=[],wrote=[];
 for(const [name,p] of Object.entries(pages)){if(only&&!name.includes(only))continue;
  const r6=path.join(R6,name+'.html');const unchanged=fs.existsSync(r6)&&norm(fs.readFileSync(r6,'utf8'))===norm(p.html);
  const file=path.join(unchanged?TMP:D,name+'.html');fs.writeFileSync(file,p.html);
  const pg=await b.newPage({viewport:{width:p.w*p.zoom,height:p.h*p.zoom},deviceScaleFactor:1});await pg.goto('file://'+file);
  const st=await pg.evaluate(()=>{let small=0;const over=[],long=[],cells=[],word=[],keys=[],ago=[],bank=[];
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
    for(const c of w.querySelectorAll('.cap')){const t=c.textContent.trim();if(['Changed','Commits','Checks','Facts','Activity'].includes(t)&&!/ ago/.test(c.parentElement.textContent))ago.push(t+': '+c.parentElement.textContent.trim().slice(0,40))}}
   return {nodes:document.querySelectorAll('.app *').length,small,over,long,cells,one,word,keys,ago,bank}});
  const fails=[st.small?'TEXT<11: '+st.small:'',st.over.length?'OVERFLOW '+st.over.join(' | '):'',st.long.length?'LINE>110 '+st.long.join(' | '):'',st.cells.length?'CELL '+st.cells.join(' | '):'',st.one?'"1 asks"':'',st.word.length?'WATCHED WORD '+st.word.join(' | '):'',st.keys.length?'WATCHED KEY '+st.keys.join(','):'',st.ago.length?'NO SOURCE AGE '+st.ago.join(' | '):'',st.bank.length?'KEY z/m/p '+st.bank.join(','):''].filter(Boolean);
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
  const lines=[...keep,...same.map(n=>`- ${n} → see ../round6/${n}.png`)].sort();
  fs.writeFileSync(uf,'# Pages that are identical to round 6\n\nNot written again, to keep the repository small. Open the round 6 file.\n\n'+lines.join('\n')+'\n')}
 console.log('written',wrote.length,'unchanged',same.length);
 if(bad){console.error(bad+' page(s) fail a check');process.exit(1)}};
