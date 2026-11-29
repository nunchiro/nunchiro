// ---- m5 frames ---------------------------------------------------------------------------------------------------------
Object.assign(P,{
 bulb:'<path d="M6 12.25h4M6.5 14.25h3M8 1.75a4.25 4.25 0 0 0-2.5 7.7v1.3h5v-1.3A4.25 4.25 0 0 0 8 1.75Z"/>',
 flask:'<path d="M6 1.75v4.5L2.9 12.4a1.2 1.2 0 0 0 1.05 1.85h8.1a1.2 1.2 0 0 0 1.05-1.85L10 6.25v-4.5M5 1.75h6"/>',
 merge:'<circle cx="4.5" cy="3.5" r="1.75"/><circle cx="4.5" cy="12.5" r="1.75"/><circle cx="11.5" cy="8" r="1.75"/><path d="M4.5 5.25v5.5M4.5 6c0 2 2.5 2 5.25 2"/>',
 eye:'<path d="M1.75 8S4 3.75 8 3.75 14.25 8 14.25 8 12 12.25 8 12.25 1.75 8 1.75 8Z"/><circle cx="8" cy="8" r="1.75"/>',
 sun:'<circle cx="8" cy="8" r="2.75"/><path d="M8 1.75v1.5M8 12.75v1.5M1.75 8h1.5M12.75 8h1.5M3.6 3.6l1 1M11.4 11.4l1 1M3.6 12.4l1-1M11.4 4.6l1-1"/>'
});
const rad=on=>`<i class="rad${on?' on':''}"></i>`;
const ok=ic('check','i s'),a=t=>`<a>${t}</a>`;
const kind=k=>`<span class="kind${k==='Not checked'?' nc':''}">${k}</span>`;
const row=(label,desc,ctl,nw)=>`<div class="srow r"><label>${label}${nw?`<i class="new">${nw===1?'NEW':nw}</i>`:''}</label><div class="d">${desc}</div><div class="ctl">${ctl}</div></div>`;
const sw=on=>`<i class="n-switch${on?' on':''}"></i>`;
const seg=(opts,on)=>`<span class="n-seg">${opts.map((o,i)=>`<span${i===on?' class="on"':''}>${o}</span>`).join('')}</span>`;
const cl=(n,g,t,cls='')=>`<div class="cl ${cls}"><span class="n">${n}</span><span class="g">${g}</span><span>${t}</span></div>`;
// m1's tree and window, plus a Digest row under Home and a wrapped (Bots) overlay
function tree5(sel,{coord,notes,states={},digest}={}){
 const r=(k,txt,st,m,cls='')=>`<div class="n-row sub ${cls}${sel===k?' sel':''}"><i class="st ${st}"></i><span class="n">${txt}</span>${coord===k?mk:''}<span class="m">${m}</span></div>`;
 const s=k=>states[k]||null;
 return `<div class="side">
 <div class="n-proj">${ic('down','i s')}<b>Home</b><span class="sp"></span></div>
 ${digest?`<div class="n-row sub${sel==='digest'?' sel':''}"><span class="mark" style="margin:0">${ic('sun','i s')}</span><span class="n">Digest</span><span class="m">${digest}</span></div>`:''}
 <div class="n-row sub">${F('nuni',16)}<span class="n">Nuni · Chief</span><span class="m">idle · 6h</span></div>
 <div class="n-proj">${ic('down','i s')}<b>nunchiro</b><span class="br">main</span><span class="sp"></span></div>
 ${notes?`<div class="n-row sub${sel==='notes'?' sel':''}"><span class="mark" style="margin:0">${ic('notes','i s')}</span><span class="n">Project notes</span><span class="m">updated 9m</span></div>`:''}
 ${r('lead','Settings search',s('lead')?.[0]||'run',s('lead')?.[1]||'2:10',s('lead')?.[2]||'')}
 ${r('idx','Search index',s('idx')?.[0]||'run',s('idx')?.[1]||'14:02')}
 ${r('keys','Keyboard map',s('keys')?.[0]||'run',s('keys')?.[1]||'6:31')}
 ${r('login','Fix login button','done','done · 1h')}
 ${r('notes2','Release notes','','idle · 3h')}
 </div>`}
function win5({sel,tabs,pane,overlay,ovTitle='Settings',wrap,h,t,sb}){
 const tb=tabs.map(([n,on,st])=>`<div class="n-tab${on?' on':''}"><i class="st ${st||''}"></i><span class="n">${n}</span>${on?ic('x','i s'):''}</div>`).join('');
 return `<div class="win" style="--h:${h||700}px"><div class="ttl"><span class="lights"><i></i><i></i><i></i></span><span class="cmdf">${ic('search','i s')}Search or run a command<span class="n-kbd k">⌘K</span></span></div>
 ${tree5(sel,t)}<div class="mainc"><div class="n-tabs">${tb}</div><div class="pane">${pane}</div></div>${sb||status}
 ${overlay?`<div class="ovl"><div class="ovl-panel"><div class="ovl-head"><b>${ovTitle}</b><span class="n-ib">${ic('x')}</span></div>${wrap?`<div class="botsv"><div class="botsv-in">${overlay}</div></div>`:overlay}</div></div>`:''}</div>`}
const TABS5=[['Settings search',1,'run'],['Search index',0,'run'],['Keyboard map',0,'done']];
const T5={coord:'lead',notes:1,states:{keys:['done','done · 20m']}};

// ---- frame 1: stage 4, checks first -----------------------------------------------------------------------------------
const cres=(d,t,s)=>`<div class="cres"><span class="ok">${ok}</span><span class="d">${d}</span><span class="t">${t}</span><span class="s">${s}</span>${a('Open')}</div>`;
const f1card=`<div class="n-card" role="group" aria-label="Proposed check"><div class="hd">${ic('flask')}<span class="who">Proposed check</span><span class="m">from 3 of your corrections · drafted by the coordinator</span></div>
<div class="rule">Text the user reads in <code>web/src</code> goes through <code>t()</code>.</div>
<span class="sh">Becomes</span>
<div class="opts3">
<div class="opt on">${rad(1)}<span>Lint rule</span><span class="x">Nunchiro runs it before review and with the judge. Enforced.</span></div>
<div class="opt dim">${rad(0)}<span>Test · Hook · Judge item</span><span class="x">The other kinds of check. Edit to switch.</span></div>
<div class="opt dim">${rad(0)}<span>Brief line ${kind('Not checked')}</span><span class="x">Only for a lesson no command can test. This one can be tested.</span></div>
</div>
<span class="sh">Draft</span>
<div class="code"><div class="fh">${ic('file','i s')}.nunchiro/checks/text-through-t.mjs<span class="m">new file · 8 lines · ESLint</span></div>
${cl(1,'+','<span class="c">// From 3 corrections, 11-25 to 11-29.</span>','add')}
${cl(2,'+','export default {','add')}
${cl(3,'+','  files: ["web/src/**/*.tsx"],','add')}
${cl(4,'+','  ignores: ["**/*.test.tsx", "web/src/mockups/**"],','add')}
${cl(5,'+','  rules: { "no-restricted-syntax": ["error", {','add')}
${cl(6,'+','    selector: "JSXText[value=/[A-Za-z]{2,}/]",','add')}
${cl(7,'+','    message: "Use t() for text the user reads." }] },','add')}
${cl(8,'+','};','add')}
</div>
<span class="sh">Run on your past cases</span>
<div class="evalb">
${cres('11-29','“No results” typed into SearchBox.tsx · your words','Settings search')}
${cres('11-27','Placeholder “Type a key” · your Undo of the merge','Keyboard map')}
${cres('11-25','“Indexing…” in IndexStatus.tsx · your Not this','Search index')}
<hr>
<div class="ln"><span class="ok">${ok}</span><span><b>3 of 3</b> past failures caught</span><span class="sp"></span><span class="ok">${ok}</span><span><b>0 of 14</b> tasks you accepted would have been held</span></div>
<span class="fine">Nunchiro ran the draft on the saved diffs, in a copy of the repo. No model judged it. 3 cases is a small sample.</span>
</div>
<div class="acts"><span class="fine">Adds 1 file and 1 line. Changes no rule you wrote.</span><span class="n-btn quiet">Not this</span><span class="n-btn secondary">Edit</span><span class="n-btn primary">Add check <span class="n-kbd">⌘⏎</span></span></div></div>`;
const f1a=win5({sel:'lead',tabs:TABS5,h:1100,t:T5,pane:chat(head('Settings search',{coord:1}),`
<div class="bot"><span class="who">Coordinator · 14:05</span><span>The label goes through <code>t()</code> now. You corrected the same kind of thing three times, so here is a check for you to decide on.</span></div>
${f1card}`,dock('Ask Claude Code'))});
const f1text=`<div class="n-card" role="group" aria-label="Proposed rule"><div class="hd">${ic('bulb')}<span class="who">Proposed rule</span><span class="m">from 3 of your corrections · cannot be a check</span></div>
<div class="rule">Keep status updates to me under 10 lines unless I ask for more.</div>
<div class="evalb">
<div class="ln">${kind('Not checked')}<span>No command can test this, so nothing enforces it. It goes into the brief as one line.</span></div>
<span class="fine">After you add it, the digest counts how often you correct this again.</span>
</div>
<div class="acts"><span class="fine">Brief lines: 3 of 5 in use.</span><span class="n-btn quiet">Not this</span><span class="n-btn secondary">Edit</span><span class="n-btn primary">Add line</span></div></div>`;
const f1b=win5({sel:'lead',tabs:TABS5,h:520,t:T5,pane:chat(head('Settings search',{coord:1}),`
<div class="bot"><span class="who">Coordinator · Tue 09:12</span>You asked for shorter updates three times. I could not turn that into a check.</div>
${f1text}`,dock('Ask Claude Code'))});
const cln=(t,x,k,on)=>`<div class="cln"><span>${t}</span>${kind(k)}${seg(['Keep','Remove'],on)}<span class="x">${x}</span></div>`;
const f1clean=`<div class="n-card" role="group" aria-label="Checks that never fired"><div class="hd">${ic('hist')}<span class="who">3 checks never fired in 60 days</span><span class="m">counted by Nunchiro, not raised by an agent</span></div>
<div>
${cln('No <code>console.log</code> in <code>crates/</code>','Ran 212 times, stopped nothing · added 09-21','Lint',0)}
${cln('The legacy settings page keeps its ids','Its folder <code>web/src/settings/legacy/</code> was deleted on 10-30 · added 09-02','Test',1)}
${cln('Screenshots attached before a UI merge','Ran 38 times, stopped nothing · added 09-14','Hook',0)}
</div>
<span class="fine">Never fired can also mean it works. A removed check can be put back for 30 days.</span>
<div class="acts"><span class="fine">17 of 20 learned items in use.</span><span class="n-btn secondary">Keep all</span><span class="n-btn primary">Remove 1, keep 2</span></div></div>`;
const wait=`<span class="s" style="color:var(--you-text);font-weight:500">Waiting</span>`;
const f1notes=`<div class="notesv"><div class="nv-h">${ic('notes')}<h3>Project notes</h3><span class="m">nunchiro</span><span class="sp"></span><span class="n-btn sm quiet">${ic('ext','i s')}Open folder</span></div>
<section class="bcard"><header>Decisions <small>written when you decide</small></header>
<div class="nrow"><span class="d">now</span><span class="t">Proposed check: text the user reads goes through t() · 3 of 3 caught, 0 of 14 held</span>${wait}</div>
<div class="nrow"><span class="d">now</span><span class="t">3 checks never fired in 60 days: keep or remove</span>${wait}</div>
<div class="nrow"><span class="d">11-29</span><span class="t">Search matches row words only</span><span class="s">you, in Settings search</span></div>
<div class="nrow"><span class="d">11-29</span><span class="t">Esc clears the box first, then closes</span><span class="s">your card</span></div></section>
${f1clean}
<div class="nv-grid" style="grid-template-columns:repeat(3,minmax(0,1fr))">
<section class="bcard"><header>Corrections <small>on this Mac only</small></header>
<div class="cg">${ic('flask','i s')}Text without t()<span class="sp"></span><span class="n-badge"><i class="st you"></i>Check proposed</span></div>
<div class="cg">${ic('bulb','i s')}Ledger, no review<span class="sp"></span><span class="n-badge">1 more to propose</span></div>
<div class="cg">Once only<small>4, not grouped yet</small></div></section>
<section class="bcard"><header>Not proposed again <small>you said no</small></header>
<div class="nrow"><span class="d">11-24</span><span class="t">One worktree for every task</span>${a('Allow again')}</div></section>
<section class="bcard"><header>Removed checks <small>kept 30 days</small></header>
<div class="nrow"><span class="d">11-02</span><span class="t">No TODO without a ticket</span>${a('Put back')}</div></section>
</div></div>`;
const f1c=win5({sel:'notes',tabs:[['Project notes',1,''],['Settings search',0,'run'],['Search index',0,'run']],h:830,t:T5,pane:f1notes});
const lrow=(k,t,d,s,w)=>`<div class="lrow">${kind(k)}<span class="t">${t}</span><span class="s">${d}</span><span class="s${w?' wt':''}">${s}</span></div>`;
const f1set=`<div class="set"><div class="snav"><span>General</span><span>Agents</span><span>Accounts</span><span class="on">Team</span><span>Bots</span><span>Plugins</span><span>Keys</span></div>
<div class="sbody">
<div class="sec-h"><h3>How this place works</h3><span class="n-field">nunchiro<span class="end">${ic('down','i s')}</span></span><span class="n-btn sm quiet">${ic('ext','i s')}Open as file</span></div>
<div class="grp">Checks</div>
${row('Way of working','A fresh Reviewer checks each task before the merge.',seg(['Build only','Build + review','Strict'],1))}
${row('Judge','A goal run is done only when this passes. Agents cannot change it. The learned checks run with it.',`<span class="n-field mono">pnpm test &amp;&amp; cargo test<span class="end">${ic('down','i s')}</span></span>`)}
${row('Reviewer from another family','The Reviewer runs on another model family than the writer.',sw(1),1)}
<div class="grp" style="display:flex;align-items:center;gap:10px">Learned <span class="sp"></span><span class="meter" style="--p:85%"><i></i>17 of 20</span></div>
<div class="lbox">
${lrow('Lint','Text the user reads goes through t()','added by you 11-29','new')}
${lrow('Hook','pnpm lint passes before review','added by you 11-12','stopped 6 tasks · last 11-27')}
${lrow('Judge item','All 8 languages have every key','added by you 10-30','stopped 4 tasks · last 11-26')}
${lrow('Test','Settings search answers in under 100 ms','added by you 11-08','stopped 2 tasks · last 11-20')}
${lrow('Lint','No console.log in crates/','added by you 09-21','never fired · 69 days',1)}
${lrow('Not checked','Brief line: status updates under 10 lines','added by you 11-18','corrected again once')}
<div class="lrow"><span></span><span class="fine">11 more · 14 checks and 3 brief lines in all</span><span></span><span class="s">${a('Show all')}</span></div>
</div>
<div class="offer" style="margin-top:8px">${ic('hist','i')}<p><b>3 checks never fired in 60 days.</b> A card asks you about them, at most once a month.</p><span class="n-btn sm secondary">Review</span></div>
<div class="grp">Learning</div>
${row('Learn from corrections','The same correction 3 times proposes a check. A text rule only when no command can test it.',seg(['Off','Propose','Checks only'],1))}
${row('Propose after','The same kind, within 30 days. At most 1 card a day, 3 a week; held during a goal run.',seg(['2','3','4'],1))}
${row('Learned items','At most 20 active, 5 of them brief lines. At the cap, a new one replaces one you pick.',seg(['10','20','40'],1),1)}
${row('Keep corrections','On this Mac, in Nunchiro\'s home, not in the repo. Secrets are masked.',seg(['30 days','90 days','1 year'],1))}
<div class="fixed">${ic('lock')}<span><b>Always on.</b> An agent cannot change these rules, its permissions or the judge, and cannot approve for you.</span><small>Cannot be turned off</small></div>
<div class="fixed inv">${ic('shield')}<span><b>Never learned.</b> Merging, permissions, budgets, the Outbox and your judge command. A learned check only adds to what must pass.</span><small>Cannot be turned off</small></div>
</div></div>`;
const f1d=win5({sel:'lead',tabs:TABS5,h:960,t:T5,pane:chat(head('Settings search',{coord:1}),'',dock('Ask Claude Code')),overlay:f1set});
const f1=`<div class="stack2"><span class="lbl2">The card, in the coordinator's chat: the check, its draft, and what it does on your past cases</span>${f1a}<span class="lbl2">Only when the lesson cannot be a check: a brief line marked "Not checked"</span>${f1b}<span class="lbl2">Project notes › Decisions: the same proposal waits there; the cleanup card (once a month at most)</span>${f1c}<span class="lbl2">How this place works: the learned list with its cap</span>${f1d}</div>`;

// ---- frame 2: bots mean memory and history ----------------------------------------------------------------------------
const nob=`<span class="nob">${ic('plus')}</span>`;
const stg=n=>`<span class="stg">${['Plan','Build','Review','Gate'].map((s,i)=>`<span class="${i<n?'was':i===n?'now':''}"><i class="st ${i<n?'done':i===n?'run':''}"></i>${s}</span>`).join('')}</span>`;
const seatl=(k,f,w,y)=>`<div class="seatl"><span class="k">${k}</span>${f}<span class="w">${w}</span><span class="y">${y}</span></div>`;
const f2board=(dim)=>`<div class="teamv"><div class="tv-h">${ic('flag')}<h3>Team</h3><span class="m">nunchiro · 2 writing · 3 scouts reading · 1 not started · landed today 1</span><span class="sp"></span>${seg(['Tasks','Room'],0)}</div>
<span class="fine">One writer per task. Reviewers and scouts only read. The reviewer comes from another model family (your rule).</span>
<section class="tk${dim?' dimmed':''}"><header>Keyboard map ${stg(1)}</header>
${seatl('Builder',F('dalsu',20,'work'),'<b>Dalsu</b> <small>· Claude · Opus 5.5</small>','8 of 9 UI tasks here passed first review · remembers 14 notes on settings')}
${seatl('Reviewer',nob,'A fresh session <small>· Codex · gpt-5-codex</small>','Another family than the writer (Claude) · starts when the build is done')}
${seatl('Scouts',`<span class="nob">${ic('eye')}</span>`,'3 read only','Callers of useFocus, the key map, the accessibility notes')}</section>
<section class="tk${dim?' dimmed':''}"><header>Search index ${stg(2)}</header>
${seatl('Builder',nob,'A fresh session <small>· Codex · gpt-5-codex</small>','No bot has index work here yet · Codex passed 5 of 6 Rust tasks here')}
${seatl('Reviewer',F('ori',20,'work'),'<b>Ori</b> <small>· Claude · Opus 5.5</small>','Another family than the writer (Codex) · 3 of 12 reviews found a problem')}</section>
<section class="tk"><header>Translations, 7 languages <span class="stg"><span class="now"><i class="st"></i>Not started</span></span></header>
${seatl('Builder',F('mina',20),'<b>Mina</b> <small>· suggested</small>',`6 of 6 translation tasks here passed · remembers the glossary ${dim?'':'&nbsp; '+a('Choose…')}`)}
${seatl('Reviewer',nob,'Picked when it starts','Another family than the writer')}</section>
<section class="tk${dim?' dimmed':''}"><header>Search box <span class="stg"><span class="was"><i class="st done"></i>Landed 13:50</span></span></header>
${seatl('Builder',`<span class="nob">${ic('flag')}</span>`,'The coordinator <small>· Claude · Opus 5.5</small>','Small enough: 1 file, 84 lines')}
${seatl('Reviewer',nob,'A fresh session <small>· Codex · gpt-5-codex</small>','Another family than the writer (Claude) · passed on round 1')}</section>
</div>`;
const TABS2=[['Team',1,''],['Settings search',0,'run'],['Search index',0,'run']];
const f2a=win5({sel:'lead',tabs:TABS2,h:680,t:T5,pane:f2board()});
const prow=(f,n,l1,l2,on,dim)=>`<div class="prow${on?' on':''}${dim?' dim':''}">${f}<b style="font-weight:500">${n}</b>${rad(on)}<span class="x">${l1}</span><span class="x">${l2}</span></div>`;
const f2pick=`<div class="pick" style="left:540px;top:150px"><div class="ph2"><b>Who builds “Translations, 7 languages”?</b><span class="sp"></span>${seg(['Builder','Reviewer'],0)}</div>
<div class="why">${ic('target','i s')}<span><b style="font-weight:600">Suggested: Mina.</b> Did 6 of 6 translation tasks here; none came back.</span></div>
${prow(F('mina',28),'Mina','Strings and docs: 6 done, 6 passed first review · last handoff 11-27, checked','Remembers 21 notes here: the glossary, the tone for each language',1)}
${prow(F('dalsu',28,'work'),'Dalsu <small>· writing Keyboard map</small>','UI: 11 done, 10 passed · strings and docs: 1 done','Remembers 14 notes here · free when its task lands',0,1)}
${prow(F('bom',28),'Bom','No task in nunchiro yet','Remembers nothing here · its 31 notes are about mail and calendar')}
${prow(`<span class="nob">${ic('plus')}</span>`,'A fresh session','No memory, no history','Reads the brief and Project notes only')}
<div class="rv">${ic('eye','i s')}<span>Reviewer: a fresh session · Codex · gpt-5-codex</span><small>another family than the writer</small>${a('Change')}</div>
<div class="acts"><span class="fine">Runs on Claude · Opus 5.5 (follows the bot)</span><span class="n-btn quiet">Cancel</span><span class="n-btn primary">Start <span class="n-kbd">⌘⏎</span></span></div></div>`;
const f2b=win5({sel:'lead',tabs:TABS2,h:680,t:T5,pane:f2board(1)+f2pick});
const pr=(k,c,p,note,sm)=>`<div class="pr"><span>${k}</span><span class="c">${c}</span><span class="bar${sm?' sm':''}" style="--p:${p}%"></span><b>${p}%</b><span class="c">${note}</span></div>`;
const srcc=k=>({you:`<span class="src">${ic('you')}from: you</span>`,talk:`<span class="src">${ic('talk')}from: a conversation</span>`})[k];
const mline=(d,t,s)=>`<div class="mrow"><span class="d">${d}</span><span class="t">${t}</span>${srcc(s)}<span class="x"></span></div>`;
const f2bot=`<span class="bot-back">← All bots</span>
<div class="bot-head">${F('dalsu',56,'work')}<div><h2>Dalsu <i class="seat">Builder on Keyboard map</i></h2><p>With you since 11-12 · 23 tasks in 2 projects · 45 notes</p><span class="dim">follows Claude Code · ran on Claude 19 times, on Codex 4</span></div><span class="n-btn primary">Open chat</span></div>
<section class="bcard"><header>Remembers about nunchiro <small>14 of its 45 notes · the rest are about other projects and are not read here</small><span class="sp"></span><span class="n-btn sm secondary">Open memory</span></header>
<div>
${mline('11-29','Search matches row words only; no fuzzy match in v1.','talk')}
${mline('11-28','Settings rows keep their ids. The tests look rows up by id.','you')}
${mline('11-24','You read PRs under 400 lines. Split bigger ones.','you')}
<div class="fine" style="padding:4px 8px">11 more lines</div>
</div></section>
<section class="bcard"><header>Track record <small>counted by Nunchiro from the task list · the bot cannot edit it</small></header>
<div class="figs4"><span><b>23</b><span class="fine">tasks done</span></span><span><b>19</b><span class="fine">passed first review</span></span><span><b>2</b><span class="fine">undone by you</span></span><span><b>12</b><span class="fine">reviews given</span></span></div>
<div>
${pr('UI · web/src','10 of 11',91,'')}
${pr('Core · Rust','3 of 5',60,'')}
${pr('Strings and docs','4 of 4',100,'small sample',1)}
${pr('Tests','2 of 3',67,'small sample',1)}
</div>
<span class="fine">Passed = merged with the judge green and no fix round. As Reviewer: 12 reviews, 3 found a real problem, 0 let one through that you undid later. Fewer than 5 tasks is a small sample and is not used to pick.</span></section>
<section class="bcard"><header>Last handoff <small>checked by Nunchiro</small><span class="sp"></span><span class="n-btn sm quiet">Show note</span></header>
<div class="hist"><span class="d">11-28 22:10</span><span>Settings search, turn 150 · notes and task list checked · 2 open tasks carried over</span><span class="ok">${ok}</span></div>
<div class="hist"><span class="d">11-26 03:15</span><span>Keyboard map · 1 task was missing from the note, finished after the check asked</span><span class="no">${ic('warn','i s')}</span></div></section>
<section class="bcard"><header>In its own words <small>SOUL.md · 12 lines</small><span class="sp"></span><span class="n-btn sm quiet">Edit</span></header>
<span style="font-size:13px">I build small and read the notes first. I ask before touching <code>ledger/</code>.</span></section>`;
const f2c=win5({sel:'lead',tabs:TABS2,h:960,t:T5,pane:f2board(),overlay:f2bot,ovTitle:'Bots',wrap:1});
const f2=`<div class="stack2"><span class="lbl2">Team: each task names its one writer and its reviewer, with one line saying why</span>${f2a}<span class="lbl2">Filling a seat: bots are listed by what they remember here and how their work went, not by a job title</span>${f2b}<span class="lbl2">The bot card: memory, track record, last handoff</span>${f2c}</div>`;

// ---- frame 3: cards only for what cannot be undone or goes outside; the rest in a daily digest ------------------------
const dl=(d,i,t,acts,cls='')=>`<div class="dl2 ${cls}"><span class="d">${d}</span>${i}<span class="t">${t}</span><span class="acts2">${acts}</span></div>`;
const O=a('Open'),U=a('Undo');
const f3list=(sel,narrow)=>`<div class="dgv">
<div class="dg-h">${ic('sun')}<h3>Digest</h3><span class="m">${narrow?'Sun 29 Nov · since 23:40':'Sun 29 Nov · since you left at 23:40 · counted by Nunchiro'}</span><span class="sp"></span>${narrow?'':seg(['Since you left','Today so far'],0)}<span class="n-btn sm secondary">Mark read</span></div>
<div class="figs4" style="gap:${narrow?18:28}px"><span><b>3</b><span class="fine">tasks merged by your rules</span></span><span><b>6</b><span class="fine">reviews, 5 passed</span></span><span><b>2</b><span class="fine">schedules ran</span></span><span><b>1</b><span class="fine">went wrong</span></span>${narrow?'':`<div class="n-btn you" style="margin-left:auto;align-self:center"><i class="st you"></i>2 cards wait for you</div>`}</div>
<div class="dsec">Went wrong <small>tried again once, then left for you to read</small></div>
${dl('04:12',`<span class="bad">${ic('warn','i s')}</span>`,'Search index stalled twice. Restarted once; it moved on at 04:31.',O)}
<div class="dsec">nunchiro <small>7 lines</small></div>
${dl('01:10',ic('eye','i s'),'Reviewer passed Keyboard map on round 2 <small>· 1 finding fixed</small>',O)}
${dl('01:12',ic('merge','i s'),'Merged by your rules: Keyboard map into settings-search <small>· judge and review passed</small>',O+U,sel?'sel':'')}
${dl('02:31',ic('merge','i s'),'Merged by your rules: Translations, 5 of 7 languages <small>· judge and review passed</small>',O+`<span class="gone">built on since</span>`)}
${dl('03:40',ic('notes','i s'),'Project notes: 2 decisions written, milestone 2 at 5 of 7',O+U)}
${dl('05:58',ic('swap','i s'),'The coordinator handed over at turn 150 <small>· handoff checked</small>',a('Show note'))}
${dl('06:58',ic('target','i s'),'Goal run done: the judge ticked 6 of 6 <small>· pnpm test &amp;&amp; cargo test</small>',O)}
${dl('06:59',ic('flask','i s'),'2 corrections noted yesterday <small>· 1 more of the same kind proposes a check</small>',O+U)}
<div class="dsec">Home <small>3 lines</small></div>
${dl('02:00',ic('moon','i s'),'Night tidy for Bom: 3 lines merged, 1 dropped <small>· the old copy is kept</small>',O+U)}
${dl('07:00',ic('hist','i s'),'Schedule ran: Release notes and CVE watch <small>· nothing new</small>',O)}
${dl('07:05',ic('check','i s'),'Open loop closed: “Send Dana the invoice” <small>· the reply was found in mail</small>',O+U)}
<div class="dsec">Suggestions <small>nothing happens unless you press</small></div>
${dl('',ic('bot','i s'),'Dalsu offers a bot for release notes <small>· the same work came back 3 times</small>',a('Create…')+a('Not now'))}
<span class="fine" style="margin-top:auto;padding:0 8px">Nothing here needs a press. Undo stays until something is built on top of the change.</span>
</div>`;
const TABS3=[['Digest',1,''],['Settings search',0,'run'],['Search index',0,'run']];
const T3={coord:'lead',notes:1,digest:'12 new',states:{keys:['done','done · 6h'],lead:['run','8:02:10']}};
const f3a=win5({sel:'digest',tabs:TABS3,h:790,t:T3,pane:f3list()});
const f3draw=`<aside class="drawer"><div class="dh">${ic('merge')}<b>Keyboard map</b><span class="n-btn sm quiet">Open task</span><span class="n-ib">${ic('x')}</span></div>
<dl class="kv"><dt>Merged</dt><dd>01:12, into <code>settings-search</code>, the coordinator's working branch. Not main.</dd>
<dt>Rule</dt><dd>“Task work: ask me” is off, so no card. ${a('Open rules')}</dd>
<dt>Writer</dt><dd>Dalsu · Claude · Opus 5.5</dd></dl>
<span class="sh">What passed</span>
<div class="chk"><div><span class="ok">${ok}</span>Judge<span class="m">pnpm test &amp;&amp; cargo test · 412 pass</span></div>
<div><span class="ok">${ok}</span>Reviewer<span class="m">Codex · round 2 · 1 finding fixed</span></div>
<div><span class="ok">${ok}</span>14 learned checks<span class="m">all passed</span></div></div>
<span class="sh">Changed <span style="font-weight:400;letter-spacing:0;text-transform:none">· 6 files · +212 −38 · ${a('Open diff')}</span></span>
<div class="fl"><span>web/src/settings/SearchBox.tsx</span><span>+84 −12</span><span>web/src/settings/useFocus.ts</span><span>+61 −9</span><span>web/src/settings/keys.ts</span><span>+37 −14</span><span>3 more</span><span>+30 −3</span></div>
<div class="undo"><span><b style="font-weight:600">Undo merge.</b> Reverts 1 merge commit on settings-search. The task goes back to Review. Nothing on main changes.</span><div class="acts"><span class="n-btn secondary">Undo merge</span></div></div></aside>`;
const f3b=win5({sel:'digest',tabs:TABS3,h:830,t:T3,pane:`<div class="dgsplit">${f3list(1,1)}${f3draw}</div>`});
const crow2=(l,d,c)=>`<div class="crow2"><label>${l}</label><span class="d">${d}</span>${c}</div>`;
const lk=t=>`<span class="lk">${ic('lock','i s')}${t}</span>`;
const sgc=on=>seg(['Card','Digest'],on);
const f3set=`<div class="set"><div class="snav"><span class="on">General</span><span>Agents</span><span>Accounts</span><span>Team</span><span>Bots</span><span>Plugins</span><span>Keys</span></div>
<div class="sbody">
<div class="sec-h"><h3>What comes to you</h3><span class="fine">A card waits for your answer. A digest line is read once and waits for nothing.</span></div>
<div class="grp">A card: it cannot be undone, goes outside, or changes what you allowed</div>
${crow2('Outbox','Mail, calendar invites, posts, payments.',`<span class="lk">On · Settings › Assistants</span>`)}
${crow2('Permissions','A command that asks, a new plugin or widget source, a setup script, another account.',lk('Always a card'))}
${crow2('Deleting for good','Closing someone else\'s session, a worktree with unmerged work, Forget in memory.',lk('Always a card'))}
${crow2('A rule change an agent proposes','Learned checks, playbook.toml edits, a new schedule.',lk('Always a card'))+crow2('A budget nearly used','At 80% of a goal run or a day. No answer: it stops at the limit.',lk('Always a card'))}
${crow2('A goal run that ends with no judge','You are the judge.',lk('Always a card'))}
${crow2('A question only you can answer','Taste and direction. One at a time.',lk('Always a card'))}
<div class="grp">A card while your rules say so</div>
${crow2('Merging into main','Follows “Into main: ask me” in each project.',`<span class="lk">On in 3 of 3 projects</span>`)}
${crow2('Before an unattended run','The direction card. Follows each project\'s rule.',`<span class="lk">Direction card in 3 of 3</span>`)}
<div class="grp">In the digest</div>
${crow2('Task merged by your rules','Into the coordinator\'s working branch. Undo reverts the merge.',sgc(1))}
${crow2('Reviews','Passed, or sent back for changes.',sgc(1))}
${crow2('Schedules','Ran, paused, resumed. A failed run goes under Went wrong.',sgc(1))}
${crow2('Notes and memory','Project notes, night tidy, open loops, corrections. Undo on each.',sgc(1))}
${crow2('Stalls and failed runs','One retry first. Then a red state on the task and a line under Went wrong.',sgc(1))}
${crow2('Suggestions','A bot offers a bot. Nothing happens unless you press.',sgc(1))}
<div class="grp">Digest</div>
${crow2('Shows','A row at the top of Home. It never uses the needs-you colour.',seg(['First open of the day','At 08:00','Off'],0))}
<div class="fixed">${ic('lock')}<span><b>Always on.</b> An agent cannot move a kind from Card to Digest, and cannot answer a card for you.</span><small>Cannot be turned off</small></div>
</div></div>`;
const f3c=win5({sel:'lead',tabs:TABS5,h:895,t:{...T5,digest:'read'},pane:chat(head('Settings search',{coord:1}),'',dock('Ask Claude Code')),overlay:f3set});
const f3=`<div class="stack2"><span class="lbl2">Morning: the Digest row at the top of Home opens one page; nothing on it needs a press</span>${f3a}<span class="lbl2">A click on a line opens it at the side: what passed, what changed, and what Undo would do</span>${f3b}<span class="lbl2">Settings › General: which kinds are cards and which are digest lines</span>${f3c}</div>`;

// ---- frame 4: no seat number; one writer per task, a budget, and the Mac's own queue --------------------------------
const f4set=`<div class="set"><div class="snav"><span>General</span><span>Agents</span><span>Accounts</span><span class="on">Team</span><span>Bots</span><span>Plugins</span><span>Keys</span></div>
<div class="sbody">
<div class="sec-h"><h3>How this place works</h3><span class="n-field">nunchiro<span class="end">${ic('down','i s')}</span></span><span class="n-btn sm quiet">${ic('ext','i s')}Open as file</span></div>
<div class="grp">Budget</div>
<div class="offer">${ic('x','i')}<p><b>“Live seats” is gone.</b> There is no number of seats to set. How much runs at once comes from the lines below.</p></div>
${row('Goal run budget','The share of your week one goal run may use, for each account. A card comes at 80%.',seg(['10%','25%','50%','None'],1),1)}
${row('Daily budget','Everything in this project in one day. A card comes at 80%.',seg(['20%','40%','None'],1),1)}
${row('Coordinator turn budget','Then a fresh session takes over with a checked handoff.',seg(['100','150','300','None'],1))}
<div class="grp">Running at once</div>
${row('Writers','One per task. A second writing seat on the same task is refused. Scouts and reviewers only read, and are not limited.',lk('Enforced by Nunchiro'),1)}
${row('Heavy work on this Mac','Compiles and test suites wait in line when CPU or memory is short. The seat says “Waiting for the Mac”.',seg(['Auto','One at a time'],0),1)}
<div class="srow r" style="color:var(--muted)"><label style="display:flex;align-items:center;gap:6px">${ic('right','i s')}Advanced</label><div class="d">Safety limit: 16 sessions at once. A stop against runaway loops, not a speed setting.</div><div class="ctl"></div></div>
<div class="fixed">${ic('lock')}<span><b>Always on.</b> An agent cannot change these rules, its permissions or the judge, and cannot approve for you.</span><small>Cannot be turned off</small></div>
<p class="place-quiet">A budget counts subscription usage where the agent reports it, and tokens where it does not.</p>
</div></div>`;
const f4a=win5({sel:'lead',tabs:TABS5,h:680,t:T5,pane:chat(head('Settings search',{coord:1}),'',dock('Ask Claude Code')),overlay:f4set});
const qd=t=>`<span class="n-badge">${ic('hist','i s')}${t}</span>`;
const mrow2=(p,t,w,s)=>`<div class="mq"><span class="p">${p}</span><code>${t}</code><span class="w">${w}</span><span class="s">${s}</span></div>`;
const f4board=`<div class="teamv"><div class="tv-h">${ic('flag')}<h3>Team</h3><span class="m">nunchiro · 2 writing · 1 reviewing · 3 scouts reading</span><span class="sp"></span><span class="meter" style="--p:64%">Run budget<i></i>16 of 25%</span><span class="meter" style="--p:68%">Today<i></i>27 of 40%</span></div>
<span class="fine">One writer per task. Reviewers and scouts only read. Heavy work takes turns on this Mac.</span>
<section class="tk"><header>Search index ${stg(1)}</header>
${seatl('Builder',nob,'A fresh session <small>· Codex · gpt-5-codex</small>','Running <code>cargo test --workspace</code> · 6:12')}</section>
<section class="tk"><header>Keyboard map ${stg(1)}</header>
${seatl('Builder',F('dalsu',20),'<b>Dalsu</b> <small>· Claude · Opus 5.5</small>',`${qd('Waiting for the Mac · 1st in line')} &nbsp;<code>pnpm test</code> · 2 of 4 cores free`)}
${seatl('Scouts',`<span class="nob">${ic('eye')}</span>`,'3 read only','Reading goes on: scouts never wait')}</section>
<section class="tk"><header>Translations, 7 languages ${stg(2)}</header>
${seatl('Builder',F('mina',20),'<b>Mina</b> <small>· Claude · Opus 5.5</small>','Done writing · 7 files')}
${seatl('Reviewer',nob,'A fresh session <small>· Codex · gpt-5-codex</small>',`${qd('Waiting for the Mac · 2nd in line')} &nbsp;<code>pnpm build</code>`)}</section>
<section class="bcard"><header>This Mac <small>CPU 94% of 10 cores · 3.1 GB of 32 GB free · 1 heavy job running, 2 in line</small><span class="sp"></span><span class="n-btn sm quiet">Run now…</span></header>
<div>
${mrow2('now','cargo test --workspace','Search index','running 6:12 · 8 cores')}
${mrow2('1st','pnpm test','Keyboard map','waiting 2:40 · needs 4 cores')}
${mrow2('2nd','pnpm build','Translations, review','waiting 0:50 · needs 4 cores')}
</div>
<span class="fine">Nothing is wrong: a waiting job starts by itself. Heavy means compiles and test suites; reading, editing and chat never wait.</span></section>
</div>`;
const status4=status.replace('<span class="sp"></span>',`<span class="ug"><span class="ag">Mac</span><span class="cap">CPU</span>${arc(94,1)}<span class="v">94%</span><span class="cap">in line</span><span class="v">2</span></span><span class="sp"></span>`);
const f4b=win5({sel:'lead',tabs:TABS2,h:700,t:T5,pane:f4board,sb:status4});
const f4c=win5({sel:'lead',tabs:TABS5,h:590,t:T5,pane:chat(head('Settings search',{coord:1}),`
<div class="bot"><span class="who">Coordinator · 02:14</span>Keyboard map is slow. I will put a second builder on it.<span class="tool">${ic('x','i s')}Open a Builder seat on Keyboard map · refused</span></div>
<div class="refuse">${ic('lock','i s')}<span><b>Refused by Nunchiro.</b> Keyboard map already has a writer: Dalsu. One writer per task.</span><span class="x">The coordinator was told: add scouts, they only read; or split the task into parts that have their own tests.</span></div>
<div class="bot"><span class="who">Coordinator · 02:15</span>Understood. I split it: the focus order stays with Dalsu, and the shortcut table is a new task with its own tests. Two scouts read the callers first.<span class="tool">${ic('check','i s')}Task split: Keyboard map · Shortcut table</span><span class="tool">${ic('eye','i s')}2 scouts started · read only</span></div>`,dock('Ask Claude Code'))});
const bud=(k,p,v)=>`<div class="bud"><span>${k}</span><span class="bar" style="--p:${p}%"></span><b>${v}</b></div>`;
const f4card=`<div class="n-card warn" role="group" aria-label="Run budget nearly used"><div class="hd">${ic('warn')}<span class="who">Run budget nearly used</span><span class="m">Settings search · goal run · 04:50</span></div>
<div>
${bud('This goal run',80,'20 of 25% of your Claude week')}
${bud('Today, nunchiro',68,'27 of 40%')}
</div>
<div class="chk"><div><span class="ok">${ok}</span>4 of 6 on the done list are ticked by the judge</div>
<div><span class="no">${ic('hist','i s')}</span>Left: Japanese and Korean, the 100 ms check<span class="m">about 8% more at this pace</span></div></div>
<p class="fine">No answer: the run stops at 25%. Seats finish their turn and the handoff note is written. Nothing is lost.</p>
<div class="acts"><span class="sp"></span><span class="n-btn quiet">Stop at the limit</span><span class="n-btn primary">Add 10% for this run <span class="n-kbd">⌘⏎</span></span></div></div>`;
const f4d=win5({sel:'lead',tabs:[['Settings search',1,'you'],['Search index',0,'run'],['Keyboard map',0,'run']],h:600,t:{coord:'lead',notes:1,states:{lead:['you','needs you','you']}},pane:chat(head('Settings search',{coord:1,st:'you'}).replace('<span class="rt">',`<span class="coord">${arc(80,1)}Run budget 80%</span><span class="rt">`),`
<div class="bot"><span class="who">Coordinator · 04:48</span>Translations are in for 5 of 7 languages. Japanese and Korean are in review.</div>
${f4card}`,dock('Ask Claude Code'))});
const f4=`<div class="stack2"><span class="lbl2">How this place works › Budget: the seat number is gone; a budget, one writer per task and the Mac's own queue replace it</span>${f4a}<span class="lbl2">Team: a seat that waits for the Mac says why and where it is in line; the status bar shows the Mac</span>${f4b}<span class="lbl2">A second writer on one task is refused; the coordinator reads why and splits the task instead</span>${f4c}<span class="lbl2">The budget shows in the chat header and the Team view; one card comes at 80%</span>${f4d}</div>`;

// ---- page ------------------------------------------------------------------------------------------------------------
const FR=[
 ['f1','4단계, 검사 먼저 (m4 수정)','같은 종류의 고침이 30일 안에 3번 쌓이면, 조정자가 문장 규칙이 아니라 검사(lint 규칙, 테스트, hook, 판정 항목)를 제안해요. 카드에는 검사 초안과, Nunchiro가 그 초안을 지난 실패 사례에 돌려 본 결과가 같이 있어요. 검사로 만들 수 없는 교훈만 "Not checked" 표시가 붙은 브리핑 한 줄로 가요. 배운 항목은 20개까지이고, 60일 동안 한 번도 걸리지 않은 검사는 정리 카드로 물어봐요.',f1,
  ['카드의 순서: 규칙 한 줄 → 무엇이 되는지(Lint rule이 골라져 있음) → 초안 파일 전체 → 지난 사례 3건 각각의 결과와 "받아들인 작업 14개 중 0개를 막음". m4의 두 숫자(잡은 수, 막았을 수)를 그대로 지켰어요.','초안은 조정자가 쓰지만, 돌려 보는 것은 Nunchiro예요(저장된 diff, 저장소 복사본). 결과 숫자는 모델이 쓰지 않아요. "Add check" 뒤에는 m4 F3의 "Review all changes"와 사용자만 누르는 Apply가 그대로 와요(그림 생략).','두 번째 창: 검사로 만들 수 없을 때만 "Proposed rule … cannot be a check". 강제되지 않는다는 것을 카드에 적고, 브리핑 한 줄은 5개까지예요.','세 번째 창: 같은 제안이 Project notes › Decisions에 "Waiting"으로 있고, 정리 카드가 그 아래 있어요. 정리 카드는 에이전트가 아니라 Nunchiro의 숫자에서 나오고, 경로가 사라진 검사만 Remove가 미리 골라져 있어요. 지운 검사는 30일 동안 "Put back"으로 되돌려요.','네 번째 창: How this place works에 "Learned 17 of 20" 목록(종류, 이름, 언제 더했는지, 몇 번 막았는지). Learning 묶음의 세 번째 선택지는 "Brief lines only"에서 "Checks only"로 바꿨어요(충돌 4).','m4에서 그대로 지킨 것: 30일 안 3번(2/4로 조정), 고침은 저장소 밖 Nunchiro 홈에 90일, 비밀 값 가림, 하루 1장 주 3장, 목표 실행 중 보류, 기본값 Propose, 거절은 기억하고 "Allow again", 배우지 않는 것(병합, 권한, 판정, 예산, Outbox).']],
 ['f2','봇은 직함이 아니라 기억과 이력','팀 화면, 자리 고르기, 봇 카드에서 봇을 "Designer bot" 같은 직함으로 보이지 않아요. 이름과 얼굴, 이 프로젝트에 대해 기억하는 것, 실적(끝낸 작업, 종류별 통과율, 마지막 인수인계)으로 보여요. 자리는 Builder와 Reviewer 둘뿐이에요. 작업마다 쓰는 에이전트는 하나이고, 리뷰어는 기본으로 다른 모델 계열에서 와요. 왜 그렇게 골랐는지 한 줄이 늘 옆에 있어요.',f2,
  ['팀 화면: 작업 카드마다 Builder 한 줄, Reviewer 한 줄, (있으면) 읽기 전용 Scouts 한 줄. 오른쪽 회색 글이 이유 한 줄이에요. 숫자는 Nunchiro가 작업 목록에서 센 것이고 모델이 쓰지 않아요.','봇이 없어도 돼요: "A fresh session"이 늘 같은 목록에 있고, 작은 일은 조정자가 직접 써요(Search box). 봇은 기억과 이력을 가져오는 선택이에요.','자리 고르기: 맨 위에 추천과 이유 한 줄. 줄마다 "이 종류의 일을 몇 개 했고 몇 개 통과했나", "이 프로젝트에 대해 몇 줄 기억하나", "마지막 인수인계". 이 프로젝트 일을 한 적 없는 봇(Bom)은 그렇게 적어요.','리뷰어는 같은 창 아래 한 줄로 이미 골라져 있어요: 작성자와 다른 계열. Change로 바꿀 수 있고, 규칙 자체는 How this place works의 "Reviewer from another family" 스위치예요(F1 네 번째 창).','봇 카드: 머리의 한 문장 직무 설명 자리에 "언제부터, 작업 몇 개, 메모 몇 줄". 그 아래 이 프로젝트에 대한 기억, 실적, 마지막 인수인계. 봇이 스스로 쓴 소개(SOUL.md)는 맨 아래로 내려갔어요.','표본이 5개보다 적은 종류는 회색 막대와 "small sample"로 보이고, 추천 이유에는 쓰지 않아요.']],
 ['f3','카드는 되돌릴 수 없는 것과 바깥으로 나가는 것만','카드로 남는 것은 일곱 가지예요: Outbox 보내기, 권한, 되돌릴 수 없는 삭제, 에이전트가 제안한 규칙 변경, 거의 다 쓴 예산, 판정 없는 목표 실행의 끝, 사용자만 답할 수 있는 질문. main 병합과 방향 카드는 사용자가 정한 규칙을 따라요. 나머지(규칙대로 된 병합, 리뷰 통과, 예약 실행, 노트 갱신 같은 것)는 아침에 한 번 읽는 Digest의 한 줄이 되고, 되돌릴 수 있으면 Undo가 붙어요.',f3,
  ['Digest는 Home 맨 위의 한 줄이에요. 열면 "자리를 비운 뒤" 일어난 일이 프로젝트별로 있어요. 숫자와 줄은 Nunchiro가 실행 기록에서 만들어요. 누를 것이 없고, "Mark read"만 있어요.','기다리는 카드는 Digest에 섞지 않아요. 오른쪽 위 "2 cards wait for you" 하나만 주황(needs-you)이고, 나머지 줄에는 주황을 쓰지 않아요. 실패는 빨강으로 "Went wrong"에 따로 모아요.','줄을 누르면 옆에 열려요(팀 화면의 옆 서랍과 같은 방식). 무엇이 통과했는지, 무엇이 바뀌었는지, Undo가 정확히 무엇을 하는지. 그 위에 다른 일이 쌓였으면 Undo 대신 "built on since"라고 적어요.','세 번째 창: Settings › General의 "What comes to you". 카드인 일곱 가지, 사용자 규칙을 따르는 두 가지, Digest로 가는 여섯 묶음. Digest 줄은 사용자가 Card로 올릴 수 있지만, 에이전트는 어느 것도 Card에서 Digest로 내릴 수 없어요.','지금 있는 카드 종류 하나하나가 어디로 가는지는 아래 표에 있어요.']],
 ['f4','자리 수 대신: 작성자 하나, 예산, Mac의 줄 세우기','"한 번에 몇 자리"라는 숫자 설정이 없어져요(2/4/6/8 설정과 자리 수를 늘려 달라는 카드). 한 번에 얼마나 돌지는 세 가지가 정해요. (1) 작업마다 쓰는 에이전트는 하나: 같은 작업에 두 번째로 쓰는 자리는 core가 거절해요. 읽기만 하는 정찰자와 검증자는 제한이 없어요. (2) 목표 실행마다, 그리고 하루마다의 예산: 한도에 가까워질 때만 카드가 와요. (3) Mac 자원 관리: 컴파일과 테스트 묶음 같은 무거운 일은 CPU와 메모리를 보고 core가 줄을 세워요.',f4,
  ['첫 창: 예전 "Live seats" 줄이 있던 Budget 묶음. 그 자리에 없어졌다는 한 줄과 새 줄 넷(Goal run budget, Daily budget, Writers, Heavy work on this Mac). 숨은 안전 한도는 접힌 Advanced 안에만 있어요.','둘째 창: 줄 서 있는 자리는 오류가 아니에요. 회색 배지 "Waiting for the Mac · 1st in line"과 이유(어느 명령이 코어 몇 개를 기다리는지)가 보이고, 주황도 빨강도 쓰지 않아요. 아래 "This Mac" 카드가 지금 도는 것과 줄을 보여 주고, 상태 막대에 Mac 눈금이 하나 더 생겨요.','읽기, 고치기, 대화는 줄을 서지 않아요. 줄을 서는 것은 컴파일과 테스트 묶음뿐이에요. 급하면 "Run now…"로 사용자가 먼저 돌릴 수 있어요.','셋째 창: 조정자가 같은 작업에 두 번째 Builder를 열려고 하면 거절돼요. 사용자에게 오는 카드는 없고, 채팅에 거절과 이유가 한 덩이로 남아요. 조정자는 이유를 읽고 작업을 나누거나 정찰자를 더해요.','넷째 창: 예산은 채팅 머리의 칩과 팀 화면의 눈금 둘로 늘 보여요. 80%에 카드 한 장: 남은 일, 이 속도면 얼마나 더 드는지, 답이 없으면 한도에서 깨끗하게 멈춘다는 것.']],
];
const host=document.getElementById('frames');
FR.forEach(([id,title,desc,html,notes],n)=>{
 host.insertAdjacentHTML('beforeend',`<section class="panel" id="${id}"><div class="phead"><span class="num">${n+1}</span><div><h2>${title}</h2><p>${desc}</p></div></div>
 <div class="pair"><span class="lbl">밝은 테마</span><div class="frame th-l" id="${id}-l">${html}</div><span class="lbl">어두운 테마</span><div class="frame th-d" id="${id}-d">${html}</div></div>
 <div class="notes"><ul>${notes.map(x=>`<li>${x}</li>`).join('')}</ul></div></section>`)});
// ?shot=f1-l shows that one frame alone (for headless screenshots)
const shot=new URLSearchParams(location.search).get('shot');
if(shot){const el=document.getElementById(shot);document.body.classList.add('shot');const box=document.createElement('div');box.className='shotbox';box.appendChild(el);document.querySelector('.wrap').prepend(box);document.querySelector('.wrap').style.padding='0'}
</script>
</body>
</html>
