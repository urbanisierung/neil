// Runner for lens-r1 (adapted from round8/render.cjs). Every page: html + Chrome PNG + blitz/<name>.png, all checks, stats.md.
const fs=require('fs'),path=require('path');
module.exports=async function run(o){
 const {chromium}=require('playwright');const {D,pages,statsFile}=o;
 const only=process.argv[2];const SHOT=path.resolve(D,'../../../../../tools/blitz-shot/target/release/blitz-shot');
 const haveBlitz=fs.existsSync(SHOT)&&!process.env.NO_BLITZ;
 fs.mkdirSync(path.join(D,'blitz'),{recursive:true});
 const b=await chromium.launch();let bad=0;const tab=[];
 for(const [name,p] of Object.entries(pages)){if(only&&!name.includes(only))continue;
  const file=path.join(D,name+'.html');fs.writeFileSync(file,p.html);
  const pg=await b.newPage({viewport:{width:p.w,height:p.h},deviceScaleFactor:1});await pg.goto('file://'+file);
  const st=await pg.evaluate(()=>{const F={small:0,over:[],cells:[],clip:[],one:false,cols:[],first:[],times:[],reason:[],filter:[],word:[]};
   for(const e of document.querySelectorAll('.app *')){const s=getComputedStyle(e);const own=[...e.childNodes].some(c=>c.nodeType==3&&c.textContent.trim());
    if(own&&parseFloat(s.fontSize)<11)F.small++;
    // a cell with its own width narrower than its text, and any clipped text
    if(own&&e.scrollWidth>e.clientWidth+1&&!e.closest('.term')&&s.display!='inline'){const t=e.textContent.trim().slice(0,28)+' '+e.scrollWidth+'>'+e.clientWidth;(e.style.width?F.cells:F.clip).push(t)}}
   for(const e of document.querySelectorAll('.line,.acts,.lhead,.sh,.r1,.nr,.nr .l1,.nr .l2,.rt,.kv'))if(e.scrollWidth>e.clientWidth+1)F.over.push(e.className+' '+e.scrollWidth+'>'+e.clientWidth+' '+e.textContent.trim().slice(0,24));
   F.one=/\b1 asks\b/.test(document.querySelector('.app').textContent);
   const cols=document.querySelectorAll('.lcol');if(cols.length>2)F.cols.push(cols.length+' columns');
   for(const c of cols){const f=c.firstElementChild;if(!f||!(f.classList.contains('sh')||f.classList.contains('cont')))F.first.push('first child is '+(f&&f.className))}
   for(const r of document.querySelectorAll('.r1[data-n]')){const mm=((r.querySelector('.xn')||{}).textContent||'').match(/×\s*(\d+)$/);if(!mm||mm[1]!=r.dataset.n)F.times.push(r.textContent.trim().slice(0,30)+' != '+r.dataset.n)}
   for(const r of document.querySelectorAll('.nr'))if(!((r.querySelector('.l2')||{}).textContent||'').trim())F.reason.push('needs-you row without a reason');
   const lh=document.querySelector('.lhead');if(!lh||!lh.querySelector('.flt'))F.filter.push('lens head has no filter field');
   for(const w of document.querySelectorAll('.watched')){const mm=w.textContent.match(/\b(live|tail|terminal)\b/i);if(mm)F.word.push(mm[0])}
   // no question or option text: no line may contain a question mark
   F.q=/\?/.test([...document.querySelectorAll('.lcol,.peek')].map(e=>e.textContent).join(' '));
   F.nodes=document.querySelectorAll('.app *').length;return F});
  const fails=[st.small?'TEXT<11: '+st.small:'',st.over.length?'OVERFLOW '+st.over.join(' | '):'',st.cells.length?'CELL '+st.cells.join(' | '):'',st.clip.length?'CLIPPED '+st.clip.join(' | '):'',st.one?'"1 asks"':'',st.cols.length?'COLUMNS '+st.cols:'',st.first.length?'FIRST '+st.first.join(','):'',st.times.length?'TIMES '+st.times.join(' | '):'',st.reason.length?'REASON '+st.reason.length:'',st.filter.length?st.filter.join():'',st.word.length?'WATCHED WORD '+st.word.join(','):'',st.q?'QUESTION MARK in list or peek':''].filter(Boolean);
  if(fails.length)bad++;
  await pg.screenshot({path:path.join(D,name+'.png')});await pg.close();
  let bz='';if(haveBlitz){const {execFileSync}=require('child_process');bz=execFileSync(SHOT,[file,path.join(D,'blitz',name+'.png'),'--width',String(p.w),'--height',String(p.h),'--dark'],{encoding:'utf8'}).trim()}
  const g=k=>(bz.match(new RegExp(k+'=([0-9.]+)'))||[])[1]||'';
  tab.push(`| ${name} | ${p.w} × ${p.h} | ${st.nodes} | ${g('nodes')} | ${g('layout_ms')} | ${g('paint_ms')} |`);
  console.log(name,p.w+'x'+p.h,'elements',st.nodes,bz,fails.join('  '))}
 await b.close();
 if(!only)fs.writeFileSync(path.join(D,statsFile),'| Page | Size | Elements (Chrome) | Nodes (Blitz) | Layout ms | Paint ms |\n|---|---|---|---|---|---|\n'+tab.join('\n')+'\n');
 if(bad){console.error(bad+' page(s) fail a check');process.exit(1)}};
