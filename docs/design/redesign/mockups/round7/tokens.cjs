// Round 5 tokens (round 4 + one change: the review mark is teal, the kind head is neutral, so blue means focus only) + contrast check. node tokens.cjs  -> prints a markdown table, exits 1 on a failure.
// [dark, light]
const T={
 bg:['#0c0d10','#f7f5f0'],panel:['#121318','#efede6'],raised:['#191b22','#e6e3da'],sel:['#1c2333','#dce3f7'],term:['#08090b','#fbfaf6'],
 bd:['#23252e','#d6d2c6'],          // divider, decorative (spacing also separates)
 ctl:['#6b6f7d','#7d7868'],         // boundary of a control: key cap, option, field, check box
 fg:['#e7e8ec','#1c1d22'],dim:['#a9acb8','#4b4d55'],faint:['#9194a0','#5c5e66'],
 acc:['#8aa6ff','#2a48b8'],accfg:['#0b1020','#ffffff'],
 red:['#f2555a','#c9302c'],redfg:['#ffa3a6','#8a1b18'],redbg:['#3a1a1e','#f6dcd8'],redbd:['#c05a60','#b8554e'],cardr:['#1d1316','#f8e6e2'],
 yel:['#f2c037','#8a6700'],yelfg:['#f2d37a','#5e4700'],warnbg:['#2e2710','#f3e7bf'],warnbd:['#9c7f2a','#8a6f1f'],
 green:['#3fb97f','#1c7d4f'],okfg:['#7fd6a8','#15593a'],okbg:['#11261c','#dcf0e4'],okbd:['#2f8a60','#3d8a63'],
 teal:['#3bb4c6','#0b7285'],     // mark: review. Was blue; blue is now the focus colour only
 violet:['#a78bfa','#6d3fd0'],grey:['#7d808c','#6c6e76'],
 scrim:['rgba(4,5,7,.62)','rgba(40,36,26,.35)'],
};
const lum=h=>{const c=[1,3,5].map(i=>parseInt(h.slice(i,i+2),16)/255).map(v=>v<=.03928?v/12.92:Math.pow((v+.055)/1.055,2.4));return .2126*c[0]+.7152*c[1]+.0722*c[2]};
const cr=(a,b)=>{const x=lum(a),y=lum(b);return (Math.max(x,y)+.05)/(Math.min(x,y)+.05)};
// [foreground, [backgrounds it is drawn on], minimum, use]
const P=[
 ['fg',['bg','panel','raised','sel','term','cardr'],7,'text, kind word ground'],
 ['bg',['fg'],7,'kind word text (inverse box)'],
 ['dim',['bg','panel','raised','sel','term','cardr'],4.5,'secondary text'],
 ['faint',['bg','panel','raised','sel','term','cardr'],4.5,'labels, ages, 11 px caps'],
 ['acc',['bg','panel','raised','sel','term'],4.5,'key text, links, selection bar'],
 ['accfg',['acc'],4.5,'pane number in focus'],
 ['redfg',['bg','cardr','redbg','term','panel'],4.5,'decision label, strip text'],
 ['yelfg',['bg','warnbg','term','panel'],4.5,'stuck words, warn strip'],
 ['okfg',['bg','okbg','term','panel','raised'],4.5,'passed, sent, +lines'],
 ['red',['bg','panel','raised','sel','redbg','cardr'],3,'mark: needs you'],
 ['yel',['bg','panel','raised','sel','warnbg'],3,'mark: stuck'],
 ['green',['bg','panel','raised','sel'],3,'mark: moving'],
 ['teal',['bg','panel','raised','sel'],3,'mark: review'],
 ['violet',['bg','panel','raised','sel'],3,'mark: pending'],
 ['grey',['bg','panel','raised','sel'],3,'mark: quiet'],
 ['ctl',['bg','panel','raised','sel','cardr'],3,'control boundary, kind head and Neil strip boundary'],
 ['redbd',['bg','cardr','redbg'],3,'decision card, ask strip boundary'],
 ['warnbd',['bg','warnbg'],3,'stuck strip boundary'],
 ['okbd',['bg','okbg'],3,'ready card boundary'],
];
let bad=0;const rows=[];
for(const [f,bgs,min,use] of P){const c=[0,1].map(t=>{const v=bgs.map(b=>cr(T[f][t],T[b][t]));const lo=Math.min(...v);if(lo<min){bad++;console.error('FAIL',t?'light':'dark',f,bgs[v.indexOf(lo)],lo.toFixed(2),'<',min)}return lo.toFixed(2)});
 rows.push(`| \`--${f}\` | ${use} | ${bgs.join(', ')} | ${min} | ${c[0]} | ${c[1]} |`)}
const css=t=>Object.entries(T).map(([k,v])=>`--${k}:${v[t]}`).join(';');
module.exports={T,css,cr};
if(require.main===module){console.log('| Token | Use | Drawn on | Min | Dark (lowest) | Light (lowest) |\n|---|---|---|---|---|---|');console.log(rows.join('\n'));process.exit(bad?1:0)}
