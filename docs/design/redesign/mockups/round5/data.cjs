// Round 5 demo data (round 4 + Neil items in the check) (invented; public repo). One fixture, so every screen can agree on the counts.
const assert=require('assert');
const V=['Add','Fix','Refactor','Document','Speed up','Trim','Port','Rename','Cache','Split','Harden','Migrate','Tidy','Audit','Upgrade'];
const O=['rate limiter','export job','login form','search index','billing webhooks','avatar route','audit log','config loader','session store','retry queue','image resizer','feature flags','email templates','cron runner','health checks','CSV import','token expiry','error pages','metrics exporter','release notes'];
let ni=0;const name=()=>{const i=(ni++*7+3)%300;return V[i%15]+' '+O[(i*13+Math.floor(i/15))%20]};
const REPO=['api','web','infra'];
const age=m=>m>=1440?Math.floor(m/1440)+'d':m>=60?Math.floor(m/60)+'h':m+'m';
const askW=[2880,1800,1560,1140,540,420,300,240,200,180,150,120,100,90,75,60,50,45,40,35,30,28,25,22,20,18,16,14,12,11,10,9,8,7,6,5,4,3,2,1];
const stuckW=[1300,900,700,600,480,400,360,300,240,200,160,130,110,90,70,55,45,35,25,15,9,7,3];
const prW=[1440,1200,900,600,300,200,120,60,30];
const Q=['Apply the migration?','Run npm audit fix?','Which key prefix to keep?','Keep the old endpoint?','Delete the unused fixtures?','Use the new retry policy?','Public or internal only?','Batch size 500 or 5,000?','Overwrite the snapshot?','Pin the minor version?'];
const SR=['CI failed: test (ubuntu)','no output for 2h','rate limited by the API','waiting on a missing token','CI failed: lint','merge conflict with main'];
const fixed=[['Rotate auth tokens','api','Drop the legacy token table?'],['Bump dependencies','web','Run npm audit fix?'],['Migrate cron to queues','infra','Apply the terraform plan?'],['Dark mode','web','Which palette for the charts?'],['Upgrade axum','api','Run the migration locally first?']];
const items=[];
askW.forEach((w,i)=>{const f=fixed[i];items.push({kind:'ask',wt:4,wait:w,title:f?f[0]:name(),repo:f?f[1]:REPO[i%3],needs:f?f[2]:Q[i%Q.length]})});
stuckW.forEach((w,i)=>items.push({kind:'stuck',wt:2,wait:w,title:name(),repo:REPO[(i+1)%3],needs:SR[i%SR.length]}));
prW.forEach((w,i)=>items.push({kind:'PR',wt:1,wait:w,title:i?name()+' #'+(452+i*3):'Add request tracing #471',repo:i?REPO[i%3]:'api',needs:i==3?'checks passed, ready to merge (yours)':'review and approve'}));
items.push({kind:'run',wt:1,wait:540,title:'nightly-deps',repo:'workflow',needs:'failed at step 3'},{kind:'run',wt:1,wait:180,title:'release-notes',repo:'workflow',needs:'finished, review the result'});
items.push({kind:'config',wt:1,wait:20,title:'Config changed by Claude: 2 keys',repo:'neil',needs:'keep or discard'});
items.forEach((it,i)=>{it.rank=it.wait*it.wt;it.age=age(it.wait);it.id=i});
items.sort((a,b)=>b.rank-a.rank||b.wait-a.wait||a.id-b.id);
items.forEach((it,i)=>{it.pos=i+1;it.profile=(i%5==2&&i<70)?'Personal':'Work'});
const cnt=k=>items.filter(i=>i.kind==k).length;
// fleet: 2,000 sessions. need + stuck + moving + review + quiet.
const repos={api:{need:15,stuck:9,mov:74,rev:118,quiet:484},web:{need:14,stuck:8,mov:81,rev:109,quiet:488},infra:{need:11,stuck:6,mov:57,rev:84,quiet:442}};
const sum=(o,k)=>Object.values(o).reduce((a,r)=>a+r[k],0);
const F={total:items.length,oldest:age(Math.max(...items.map(i=>i.wait))),k:{ask:cnt('ask'),stuck:cnt('stuck'),pr:cnt('PR'),run:cnt('run'),config:cnt('config')},
 f:{mov:sum(repos,'mov'),rev:sum(repos,'rev'),quiet:sum(repos,'quiet')},prof:[['Work',items.filter(i=>i.profile=='Work').length],['Personal',items.filter(i=>i.profile=='Personal').length]],
 next:items.slice(1,4)};
// every state that a screen shows goes through this
function check(S,fleet=2000){const k=S.k;assert.equal(k.ask+k.stuck+k.pr+k.run+k.config+(k.neil||0),S.total,'kinds != total');
 assert.equal(k.ask+k.stuck+S.f.mov+S.f.rev+S.f.quiet,fleet,'fleet != '+fleet);assert.equal(S.prof.reduce((a,p)=>a+p[1],0),S.total,'profiles != total');return S}
check(F);assert.equal(sum(repos,'need'),F.k.ask);assert.equal(sum(repos,'stuck'),F.k.stuck);
assert.deepEqual([F.total,F.k.ask,F.k.stuck,F.k.pr,F.k.run,F.k.config],[75,40,23,9,2,1]);
assert.equal(items[3].title,'Dark mode');
// B: item 1 was answered. It left the queue and its session moves again.
const B=check({...F,total:74,oldest:age(items[1].wait),k:{...F.k,ask:39},f:{...F.f,mov:213},prof:[['Work',F.prof[0][1]-1],F.prof[1]],next:items.slice(2,5)});
// A: one new ask arrived (a moving session stopped to ask).
const arrival={kind:'ask',title:'Typed error codes',repo:'api',age:'now',needs:'Return 422 or 400 for a bad cursor?',profile:'Work'};
const A=check({...F,total:76,k:{...F.k,ask:41},f:{...F.f,mov:211},prof:[['Work',F.prof[0][1]+1],F.prof[1]]});
// Z: nothing waits.
const Z=check({total:0,oldest:null,k:{ask:0,stuck:0,pr:0,run:0,config:0},f:{mov:230,rev:330,quiet:1440},prof:[['Work',0],['Personal',0]],next:[]});
module.exports={items,F,B,A,Z,arrival,repos,name,age,check,REPO};
if(require.main===module){console.log(F,items.slice(0,8).map(i=>[i.pos,i.kind,i.title,i.age,i.rank].join(' ')),'PR pos',items.find(i=>i.kind=='PR').pos,F.prof)}
